use super::*;
use crate::runtime::vm::scope::{Next, Phase};

impl Session {
    pub(in crate::runtime::debug_tools::trace) fn vm_filter_start(
        &mut self,
        tree: Expr,
        state: TraceEvalState,
        value: Expr,
    ) -> Result<Next, EvalError> {
        let Expr::Call { head, args } = tree else {
            return self
                .finish_trace_filter_root(tree, state.output, value)
                .map(Next::Return);
        };
        if !is_system_symbol_name(&head, "List") {
            return self
                .finish_trace_filter_root(Expr::call_shared(head, args), state.output, value)
                .map(Next::Return);
        }
        let work = FilterWork {
            mode: state.output,
            original_value: value,
            pattern: state.pattern,
            levels: state.levels,
            include_heads: state.include_heads,
            current: LevelWork::from_items(args.into_vec()),
            parents: Vec::new(),
        };
        self.vm_filter(work, None)
    }
    pub(in crate::runtime::debug_tools::trace) fn vm_filter_continue(
        &mut self,
        state: TraceFilterState,
        matched: bool,
    ) -> Result<Next, EvalError> {
        let (mut work, mut leaf) = state.thaw_filter();
        let pending = if leaf.apply_match(matched, work.mode == TraceOutput::Detail) {
            finish_leaf(&mut work, leaf, true);
            None
        } else {
            Some(leaf)
        };
        self.vm_filter(work, pending)
    }
    fn vm_filter(
        &mut self,
        mut work: FilterWork,
        mut pending: Option<LeafWork>,
    ) -> Result<Next, EvalError> {
        loop {
            let mut leaf = if let Some(leaf) = pending.take() {
                leaf
            } else {
                match work.current.remaining.next() {
                    Some(Expr::Call { head, args }) if is_system_symbol_name(&head, "List") => {
                        let child = LevelWork::from_items(args.into_vec());
                        work.parents
                            .push(std::mem::replace(&mut work.current, child));
                        continue;
                    }
                    Some(value) => match start_leaf(&mut work, value) {
                        Some(leaf) => leaf,
                        None => continue,
                    },
                    None => {
                        if let Some(mut parent) = work.parents.pop() {
                            append_child(&mut parent.emitted, work.current.emitted);
                            work.current = parent;
                            continue;
                        }
                        let trace = Expr::call(system_expr("List"), work.current.emitted);
                        return self
                            .finish_trace_filter_root(trace, work.mode, work.original_value)
                            .map(Next::Return);
                    }
                }
            };
            let matched = loop {
                let Some(candidate) = leaf.candidates.current() else {
                    if leaf.next_field(&work) {
                        continue;
                    }
                    break false;
                };
                let matched = if work.pattern.is_none() {
                    true
                } else if leaf.patterns.pattern_count() == 0 {
                    false
                } else {
                    let pattern = leaf
                        .patterns
                        .pattern_at(leaf.pattern_index, work.pattern.as_ref());
                    let (predicate, _) =
                        crate::runtime::vm::scope::pattern(self, pattern, candidate)?;
                    if let Some(truth) = truthiness_symbol(&predicate) {
                        truth
                    } else {
                        return Ok(Next::Eval(
                            predicate,
                            Phase::Trace(Box::new(super::super::vm::VmTrace::Filter(
                                work.freeze_filter(leaf),
                            ))),
                        ));
                    }
                };
                if leaf.apply_match(matched, work.mode == TraceOutput::Detail) {
                    break true;
                }
            };
            finish_leaf(&mut work, leaf, matched);
        }
    }
}
