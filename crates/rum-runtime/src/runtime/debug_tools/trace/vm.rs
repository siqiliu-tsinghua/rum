use super::filter::TraceFilterState;
use super::*;
use crate::runtime::vm::scope::{Next, Phase};

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum VmTrace {
    Default(Symbol, SharedArgs),
    Body(TraceEvalState, OutputMark, bool),
    Filter(TraceFilterState),
}

impl Session {
    pub(in crate::runtime) fn vm_trace_start(
        &mut self,
        name: Symbol,
        args: SharedArgs,
    ) -> Result<Next, EvalError> {
        match self.raw_option_value_for_symbol(None, &name, "Heads") {
            Some((v, true)) => Ok(Next::Eval(
                v,
                Phase::Trace(Box::new(VmTrace::Default(name, args))),
            )),
            v => self.vm_trace_body(
                name,
                args,
                v.is_some_and(|(v, _)| is_system_symbol_name(&v, "True")),
            ),
        }
    }

    fn vm_trace_body(
        &mut self,
        name: Symbol,
        args: SharedArgs,
        default: bool,
    ) -> Result<Next, EvalError> {
        let output = match name.name() {
            "TracePrint" => TraceOutput::Print,
            "TraceDetail" => TraceOutput::Detail,
            _ => TraceOutput::Structured,
        };
        let (body, pattern, levels, include_heads) = match args.as_ref() {
            [body] => (body, None, None, default),
            [body, pattern] => (body, Some(pattern), None, default),
            [body, pattern, third] => {
                if let Some(heads) = parse_heads_option(third) {
                    (body, Some(pattern), None, heads)
                } else if let Some(levels) = parse_standard_level_spec(third) {
                    (body, Some(pattern), Some(levels), default)
                } else {
                    return Ok(Next::Return(self.invalid_call_with_arg_form(name.name(),&args,"expected a standard levelspec or Heads -> True|False in the current structured-trace subset")));
                }
            }
            [body, pattern, level, option] => {
                let Some(levels) = parse_standard_level_spec(level) else {
                    return Ok(Next::Return(self.invalid_call_with_arg_form(name.name(),&args,"expected a standard levelspec as the third argument in the current structured-trace subset")));
                };
                let Some(heads) = parse_heads_option_with_default(option, default) else {
                    return Ok(Next::Return(self.invalid_call_with_arg_form(name.name(),&args,"expected Heads -> True|False as the optional fourth argument in the current structured-trace subset")));
                };
                (body, Some(pattern), Some(levels), heads)
            }
            _ => {
                return Ok(Next::Return(self.invalid_call_with_arg_range(
                    name.name(),
                    &args,
                    2,
                    4,
                )));
            }
        };
        let state = TraceEvalState {
            original: body.clone(),
            pattern: pattern.cloned(),
            levels,
            include_heads,
            output,
        };
        let previous = self.tracing_enabled;
        let mark = self.output_mark();
        self.tracing_enabled = true;
        Ok(Next::Eval(
            body.clone(),
            Phase::Trace(Box::new(VmTrace::Body(state, mark, previous))),
        ))
    }
}
impl VmTrace {
    pub(in crate::runtime) fn mark(&self) -> Option<(OutputMark, bool)> {
        if let Self::Body(_, m, p) = self {
            Some((*m, *p))
        } else {
            None
        }
    }
    pub(in crate::runtime) fn resume(
        self,
        s: &mut Session,
        result: Result<Expr, EvalError>,
    ) -> Result<Next, EvalError> {
        match self {
            Self::Default(name, args) => {
                s.vm_trace_body(name, args, is_system_symbol_name(&result?, "True"))
            }
            Self::Body(state, mark, prior) => {
                let value = match result {
                    Ok(value) => value,
                    Err(e) => {
                        s.restore_trace_capture_on_error(mark, prior);
                        return Err(e);
                    }
                };
                let (value, events, depths) = s.finish_trace_event_capture(mark, prior, value)?;
                let tree = if state.output == TraceOutput::Detail {
                    s.structured_trace_detail_expr_from_events(&state.original, &events, &depths)
                } else {
                    s.structured_trace_expr_from_events(&state.original, &events, &depths)
                };
                s.vm_filter_start(tree, state, value)
            }
            Self::Filter(state) => {
                s.vm_filter_continue(state, is_system_symbol_name(&result?, "True"))
            }
        }
    }
}

impl VmTrace {
    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        if let Self::Filter(filter) = self {
            filter.visit_capacity(v);
        }
    }
}
