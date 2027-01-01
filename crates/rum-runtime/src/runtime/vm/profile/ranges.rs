use super::*;
use crate::runtime::vm::guest::BuildProof;

impl Active {
    pub(in crate::runtime::vm) fn phase(
        &mut self,
        s: &Session,
        depth: usize,
        end: End,
        phase: Phase,
        success: Outcome,
    ) {
        if !profiling::lexical_profile_enabled() {
            return;
        }
        use Phase::*;
        let source = evaluation_profile_current_source_symbol();
        let explicit = matches!(
            phase,
            SetRhsEvaluate
                | SetRhsSuspend
                | SetFinish
                | SetTryListDestructuring
                | SetTryAssociationLvalue
                | SetPrepareLhs
                | WhileTestEvaluate
                | WhileTestSuspend
                | WhileBodyEvaluate
                | WhileBodySuspend
                | CompoundItemEvaluate
                | CompoundItemSuspend
                | FunctionApplyEvaluate
                | CatchEvalTotal
                | CatchBodyEvaluate
                | CatchResumeAfterBody
                | ModuleTotal
                | ModuleInitializers
                | ModuleInitializer
                | ModuleBody
        );
        let incoming = phase == CatchResumeAfterBody;
        let policy = match phase {
            CatchResumeAfterBody => Policy::Incoming(success),
            SetTryAssociationLvalue | SetTryListDestructuring => Policy::ApplicableExpr,
            _ => phase.site().policy,
        };
        let key = AggregateKey::Runtime {
            phase: phase.name(),
            source,
        };
        self.start(
            s,
            Extent {
                depth,
                end,
                key,
                source,
                success,
                explicit,
                incoming,
            },
            policy,
            None,
        );
    }

    pub(in crate::runtime::vm) fn builtin(
        &mut self,
        s: &Session,
        depth: usize,
        end: End,
        symbol: Symbol,
        arity: usize,
    ) {
        if !profiling::lexical_profile_enabled() {
            return;
        }
        s.record_profile_builtin_application(&symbol);
        if profiling::vm_builtin_timing_enabled() {
            let source = evaluation_profile_current_source_symbol();
            let key = AggregateKey::Builtin {
                symbol,
                source,
                arity: arity.min(u16::MAX as usize) as u16,
            };
            self.start(
                s,
                Extent {
                    depth,
                    end,
                    key,
                    source,
                    success: Outcome::Ok,
                    explicit: true,
                    incoming: false,
                },
                Policy::Expr,
                None,
            );
        }
    }

    pub(in crate::runtime::vm) fn selected(
        &mut self,
        s: &Session,
        depth: usize,
        end: End,
        kind: &'static str,
        symbol: Symbol,
        index: usize,
        evaluates: bool,
    ) {
        if !profiling::lexical_profile_enabled() {
            return;
        }
        match kind {
            "down_value_rhs_eval" => s.record_profile_down_value_application(&symbol),
            "sub_value_rhs_eval" => s.record_profile_sub_value_application(&symbol),
            _ => {}
        }
        let guard = evaluation_profile_definition_source(symbol);
        let source = evaluation_profile_current_source_symbol();
        let key = AggregateKey::Definition {
            kind,
            symbol,
            index: index.min(u32::MAX as usize) as u32,
        };
        self.start(
            s,
            Extent {
                depth,
                end,
                source,
                key,
                success: Outcome::Some,
                explicit: false,
                incoming: false,
            },
            Policy::OptionalExpr,
            Some(guard),
        );
        self.phase(s, depth, end, Phase::DefinitionRhsTotal, Outcome::Ok);
        if evaluates {
            self.phase(
                s,
                depth,
                End::Rhs,
                Phase::DefinitionRhsEvaluate,
                Outcome::Ok,
            );
        }
    }
}

impl Turn<'_> {
    pub(in crate::runtime::vm) fn work(&mut self, remaining: usize) {
        self.active.close(self.depth, End::Work(remaining), None);
    }

    pub(in crate::runtime::vm) fn phase(&mut self, s: &Session, end: End, phase: Phase) {
        self.active.phase(s, self.depth, end, phase, Outcome::Ok);
    }

    pub(in crate::runtime::vm) fn builtin(
        &mut self,
        s: &Session,
        end: End,
        symbol: Symbol,
        arity: usize,
    ) {
        self.active
            .admitted_until(s, self.depth, end, symbol, arity, true);
    }

    #[inline]
    pub(in crate::runtime::vm) fn rhs(&mut self, s: &Session, end: End) {
        self.phase(s, end, Phase::SetRhsEvaluate);
        self.phase(s, end, Phase::SetRhsSuspend);
    }

    pub(in crate::runtime::vm) fn finish_probe(&mut self) {
        self.active.close(self.depth, End::Probe, None);
    }

    /// A decline completes at the classifier. A selected route owns every
    /// child down to the saved work watermark, including nested stores.
    pub(in crate::runtime::vm) fn applicable(&mut self, remaining: usize, accepted: bool) {
        if !accepted {
            self.finish_probe();
        } else if let Some(live) = self
            .active
            .0
            .last_mut()
            .filter(|l| l.extent.depth == self.depth && l.extent.end == End::Probe)
        {
            live.extent.end = End::Work(remaining);
            live.extent.success = Outcome::Some;
        }
    }

    pub(in crate::runtime::vm) fn attempt(&mut self, s: &Session, phase: Phase) {
        self.active
            .phase(s, self.depth, End::Probe, phase, Outcome::None);
    }
}

impl Active {
    pub(in crate::runtime::vm) fn admitted(
        &mut self,
        s: &Session,
        depth: usize,
        name: Symbol,
        arity: usize,
        canonical: bool,
    ) {
        self.admitted_until(s, depth, End::Next, name, arity, canonical);
    }

    pub(in crate::runtime::vm) fn admitted_until(
        &mut self,
        s: &Session,
        depth: usize,
        end: End,
        name: Symbol,
        arity: usize,
        canonical: bool,
    ) {
        if !profiling::lexical_profile_enabled() {
            return;
        }
        let stage = if s
            .builtin_dispatch_spec_for_symbol(&name)
            .is_some_and(|spec| spec.dispatch == crate::runtime::BuiltinDispatch::SpecialForm)
        {
            Phase::CallStageSpecialForm
        } else {
            Phase::CallStageOrdinaryBuiltin
        };
        self.phase(s, depth, end, stage, Outcome::Some);
        self.builtin(s, depth, end, name, arity);
        if canonical && name.is_system_name("Catch") {
            self.phase(s, depth, End::Next, Phase::CatchEvalTotal, Outcome::Ok);
        }
        if canonical && name.is_system_name("Module") {
            s.record_profile_eval_module_entry();
            self.phase(s, depth, End::Next, Phase::ModuleTotal, Outcome::Ok);
        }
    }

    pub(in crate::runtime::vm) fn scope_child(
        &mut self,
        s: &Session,
        depth: usize,
        scope: &super::super::scope::Phase,
    ) {
        let Some(phase) = scope.profile_child() else {
            return;
        };
        if phase == Phase::FunctionApplyEvaluate {
            self.phase(
                s,
                depth - 1,
                End::Next,
                Phase::CallStageFunction,
                Outcome::Some,
            );
        }
        self.phase(s, depth, End::Frame, phase, Outcome::Ok);
        let suspend = match phase {
            Phase::WhileTestEvaluate => Phase::WhileTestSuspend,
            Phase::WhileBodyEvaluate => Phase::WhileBodySuspend,
            _ => return,
        };
        self.phase(s, depth, End::Frame, suspend, Outcome::Ok);
    }

    pub(in crate::runtime::vm) fn catch_resume(
        &mut self,
        s: &Session,
        depth: usize,
        error: Option<&EvalError>,
    ) {
        self.phase(
            s,
            depth,
            End::Next,
            Phase::CatchResumeAfterBody,
            error.map_or(Outcome::Ok, error_outcome),
        );
    }
}

impl Session {
    /// Build and scalar handlers complete synchronously at the ABI. Loans
    /// and control builtins instead keep the range on the caller machine.
    #[cold]
    pub(in crate::runtime::vm) fn profile_leaf(
        &mut self,
        handler: crate::runtime::BuiltinFn,
        name: Symbol,
        args: &rum_core::SharedArgs,
    ) -> Result<rum_core::Expr, EvalError> {
        self.profile_admitted_leaf(handler, name, args, None)
    }

    #[cold]
    pub(in crate::runtime::vm) fn profile_build_leaf(
        &mut self,
        handler: crate::runtime::BuiltinFn,
        name: Symbol,
        args: &rum_core::SharedArgs,
        proof: BuildProof,
    ) -> Result<rum_core::Expr, EvalError> {
        self.profile_admitted_leaf(handler, name, args, Some(proof))
    }

    #[inline(always)]
    fn profile_admitted_leaf(
        &mut self,
        handler: crate::runtime::BuiltinFn,
        name: Symbol,
        args: &rum_core::SharedArgs,
        proof: Option<BuildProof>,
    ) -> Result<rum_core::Expr, EvalError> {
        let mut leaf = Active::default();
        leaf.admitted(self, 0, name, args.len(), false);
        let result = match proof {
            Some(proof) => self.invoke_build_body(handler, name, args, proof),
            None => self.invoke_vm_body(handler, name, args),
        };
        leaf.returned(0, result.as_ref().err());
        result
    }
}

impl super::super::machine::Machine {
    /// The classifier can yield a value without invoking the handler.
    pub(in crate::runtime::vm) fn listable(
        &self,
        s: &mut Session,
        head: &rum_core::Expr,
        args: &[rum_core::Expr],
        attrs: crate::runtime::AttributeSet,
        profile: &mut Active,
    ) -> Result<crate::runtime::ThreadingDispatch, EvalError> {
        use crate::runtime::ThreadingDispatch;
        if self.program.profile.is_none() {
            return s.dispatch_listable_stage(head, args, attrs);
        }
        let depth = self.frames.len();
        profile.phase(
            s,
            depth,
            End::Probe,
            Phase::CallStageListable,
            Outcome::None,
        );
        let result = s.dispatch_listable_stage(head, args, attrs);
        if matches!(
            result,
            Ok(ThreadingDispatch::Threaded(_) | ThreadingDispatch::Mismatch)
        ) {
            if let Some(live) = profile
                .0
                .last_mut()
                .filter(|l| l.extent.depth == depth && l.extent.end == End::Probe)
            {
                live.extent.success = Outcome::Some;
            }
        }
        profile.close(depth, End::Probe, result.as_ref().err());
        result
    }
}
