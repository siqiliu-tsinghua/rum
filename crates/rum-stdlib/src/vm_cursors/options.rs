use crate::option_consumers::OptionConsumer;
use rum_core::{Expr, SharedArgs};
use rum_runtime::kernel_api::{
    EvalError, FrameRootTrace, FrameRootVisitor, Session, call_items_with_head, system_expr,
    vm_reconstruct::library::{self, Cursor, Next},
};

#[derive(FrameRootTrace)]
struct Options {
    owner: OptionConsumer,
    generation: u64,
    args: SharedArgs,
    pending: Vec<Expr>,
    resolved: Vec<Expr>,
    key: Option<Expr>,
}

pub(crate) fn read<'a>(
    s: &mut Session,
    owner: OptionConsumer,
    args: SharedArgs,
    explicit: impl IntoIterator<Item = &'a Expr> + Clone,
) -> library::Result {
    let Some((generation, mut pending)) = s.vm_option_snapshot(owner) else {
        return Ok(Next::Done(system_expr("$Failed")));
    };
    // A flattened iterator has no exact lower size hint. Reserve as for
    // extend_from_slice so group boundaries do not change pending capacity.
    pending.reserve(explicit.clone().into_iter().count());
    pending.extend(explicit.into_iter().cloned());
    pending.reverse();
    Ok(Next::Run(Box::new(Options {
        owner,
        generation,
        args,
        pending,
        resolved: Vec::new(),
        key: None,
    })))
}

impl Cursor for Options {
    fn advance(mut self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> library::Result {
        if !s.vm_option_snapshot_current(self.owner, self.generation) {
            return Ok(Next::Done(system_expr("$Failed")));
        }
        let delayed = self.key.is_some();
        if let Some(key) = self.key.take() {
            self.resolved.push(Expr::call(
                system_expr("Rule"),
                vec![
                    key,
                    answer.ok_or_else(|| EvalError::VmError("missing option value".into()))?,
                ],
            ));
        }
        let Some(opt) = self.pending.pop() else {
            return match self.owner {
                OptionConsumer::Uncompress => {
                    crate::strings::vm_uncompress_options(s, self.args, &self.resolved)
                }
                OptionConsumer::StringCases | OptionConsumer::StringReplace => {
                    crate::strings::patterns::vm::finish_options(
                        s,
                        self.owner,
                        self.args,
                        &self.resolved,
                    )
                }
                OptionConsumer::ContainsAll
                | OptionConsumer::ContainsAny
                | OptionConsumer::ContainsExactly
                | OptionConsumer::ContainsNone
                | OptionConsumer::ContainsOnly
                | OptionConsumer::DisjointQ
                | OptionConsumer::DuplicateFreeQ
                | OptionConsumer::IntersectingQ
                | OptionConsumer::SubsetQ => {
                    // An armed cursor grant must include the completed final
                    // rule and any growth from adopting its delayed answer.
                    if delayed && s.active_memory_limit().is_some() {
                        return Ok(Next::Run(self));
                    }
                    crate::predicates::collections::vm::finish_options(
                        s,
                        self.owner,
                        self.args,
                        &self.resolved,
                    )
                }
                OptionConsumer::Union
                | OptionConsumer::Intersection
                | OptionConsumer::Complement => {
                    crate::structure_ops::ordering_sets::vm_set::finish_options(
                        s,
                        self.owner,
                        self.args,
                        &self.resolved,
                    )
                }
                _ => Err(EvalError::VmError("unsupported VM option consumer".into())),
            };
        };
        if let Some([key, body]) = call_items_with_head(&opt, &system_expr("RuleDelayed")) {
            self.key = Some(key.clone());
            return Ok(Next::Call(body.clone(), self));
        }
        self.resolved.push(opt);
        Ok(Next::Run(self))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        library::visit_args(&self.args, v);
        v.visit_vm_capacity(
            self.pending.capacity() + self.resolved.capacity(),
            size_of::<Expr>(),
        );
    }
}

pub(crate) fn same_test(options: &[Expr]) -> Option<&Expr> {
    let mut result = None;
    for opt in options {
        let Expr::Call { head, args } = opt else {
            return None;
        };
        let [key, value] = args.as_ref() else {
            return None;
        };
        if !rum_runtime::kernel_api::is_system_symbol_name(head, "Rule") {
            return None;
        }
        let key = rum_runtime::kernel_api::expr_as_string(key)
            .or_else(|| rum_runtime::kernel_api::expr_as_symbol(key).map(|s| s.name()));
        if key != Some("SameTest") {
            return None;
        }
        result = Some(value);
    }
    result.filter(|v| !rum_runtime::kernel_api::is_system_symbol_name(v, "Automatic"))
}
