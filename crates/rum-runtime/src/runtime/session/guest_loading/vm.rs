//! A Get transaction opens once and lowers each next form in the context
//! left by the preceding form. The cursor owns the active form's unwind scope.
use super::*;
use crate::runtime::vm::scope::{Next, Phase, Retirement};

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct FileCursor {
    transaction: Arc<GuestFileTransaction>,
    pub(in crate::runtime) keys_in_guard: bool,
    script: GuestScriptCursor,
    scope: GuestFormScope,
}

impl FileCursor {
    pub(in crate::runtime) fn open(s: &mut Session, path: PathBuf) -> Result<Next, EvalError> {
        let text = match s
            .file_io()
            .ok_or(EvalError::NoFileIoProvider)?
            .read_to_string(&path)
        {
            Ok(text) => text,
            Err(source) => {
                s.emit_loader_message(
                    "Get",
                    &EvalError::Io {
                        path: path.display().to_string(),
                        source,
                    },
                );
                return Ok(Next::Return(system_expr("$Failed")));
            }
        };
        let source = Arc::new(GuestFileSource { path, text });
        let transaction = GuestFileTransaction::start_vm(s, &source);
        let start = s.output_mark();
        let forms = match split_script_into_forms(&source.text) {
            Ok(forms) => forms,
            Err(e) => return close(s, &transaction, start, Err(e.into())),
        };
        let script = GuestScriptCursor {
            plan: Arc::new(GuestScriptPlan { source, forms }),
            form: 0,
            last_value: system_expr("Null"),
            last_termination: None,
            start,
            completed_end: start,
            caller_stack: Arc::new(GuestCallerStack::capture(s)),
        };
        Self::advance(s, transaction, script, false)
    }

    fn advance(
        s: &mut Session,
        transaction: Arc<GuestFileTransaction>,
        script: GuestScriptCursor,
        keys_in_guard: bool,
    ) -> Result<Next, EvalError> {
        let Some(form) = script.plan.forms.get(script.form) else {
            s.last_message_list = s.messages.after_vec(script.start);
            s.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::LastMessageList,
            );
            return close(s, &transaction, script.start, Ok(script.last_value));
        };
        let scope = GuestFormScope::enter(
            s,
            GuestFormIdentity {
                file_depth: s.load_stack.len(),
                form: script.form,
            },
            script.caller_stack.clone(),
        );
        let expr = if s.active_accepted_request_is_cancelled() {
            Err(EvalError::Cancelled)
        } else {
            match form {
                ScriptForm::Parsed { syntax, .. } => s.lower_syntax_expr(syntax),
                ScriptForm::Unparsed { text, source_span } => {
                    let source = &script.plan.source.text[source_span.start..source_span.end];
                    parse_script_form_with_source(text, source, source_span.start)
                        .map_err(EvalError::from)
                        .and_then(|syntax| s.lower_syntax_expr(&syntax))
                }
            }
        };
        let cursor = Self {
            transaction,
            keys_in_guard,
            script,
            scope,
        };
        match expr {
            Ok(expr) => Ok(Next::Eval(expr, Phase::File(Box::new(cursor)))),
            Err(e) => cursor.resume(s, Err(e)),
        }
    }

    pub(in crate::runtime) fn resume(
        mut self,
        s: &mut Session,
        result: Result<Expr, EvalError>,
    ) -> Result<Next, EvalError> {
        // The VM restores each evaluation prefix on its own return edge.
        // The file owns the form environment, not another stack replacement.
        match s.finish_guest_form(&mut self.script, &self.scope, result, false) {
            Ok(()) => Self::advance(s, self.transaction, self.script, self.keys_in_guard),
            Err(e) => close(s, &self.transaction, self.script.start, Err(e)),
        }
    }

    pub(in crate::runtime) fn leave_segment(&self, s: &mut Session) {
        self.scope.restore(s, false);
    }
    pub(in crate::runtime) fn loader(&self) -> &LoaderSnapshot {
        &self.transaction.snapshot
    }

    pub(in crate::runtime) fn retirement(&self, replacing: bool) -> Retirement {
        let tags = if self.keys_in_guard && !replacing {
            LoaderTags::default()
        } else {
            self.loader().message_tags()
        };
        Retirement::File(self.scope.clone(), self.transaction.clone(), tags)
    }

    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        self.transaction.visit_vm_capacity(v, self.keys_in_guard);
        self.script.caller_stack.visit_vm_capacity(v);
        v.visit_vm_capacity(1, size_of::<GuestScriptPlan>() + 2 * size_of::<usize>());
        v.visit_vm_capacity(1, size_of::<GuestFileSource>() + 2 * size_of::<usize>());
        v.visit_vm_capacity(self.script.plan.forms.capacity(), size_of::<ScriptForm>());
        v.visit_vm_capacity(self.script.plan.source.text.capacity(), 1);
        v.visit_vm_capacity(self.script.plan.source.path.capacity(), 1);
    }
}

fn close(
    s: &mut Session,
    transaction: &GuestFileTransaction,
    start: OutputMark,
    result: Result<Expr, EvalError>,
) -> Result<Next, EvalError> {
    transaction.finish_vm(s, start, result).map(Next::Return)
}
