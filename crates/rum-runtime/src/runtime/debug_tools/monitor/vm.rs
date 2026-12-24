//! Option syntax and both reads precede the monitor scope. The startup,
//! terminal and event displays are best-effort children of that scope.
use super::*;
use crate::runtime::vm::scope::{Next, Phase, Retirement};

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Monitor {
    Syntax(SharedArgs),
    Evaluation(SharedArgs, Option<SymbolOptions>),
    Step(SharedArgs, Option<SymbolOptions>, Option<Expr>),
    DisplayStart(usize, Expr),
    Body,
    DisplayEnd(usize, Result<Expr, EvalError>),
    Event(EventCursor),
}
#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct EventCursor {
    len: usize,
    index: usize,
    evaluation: bool,
    stage: EventStage,
}
#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
enum EventStage {
    Display,
    Step,
    Evaluation,
}

fn child(expr: Expr, phase: Monitor) -> Next {
    Next::Eval(expr, Phase::Monitor(Box::new(phase)))
}

impl Monitor {
    pub(in crate::runtime) fn start(s: &mut Session, args: SharedArgs) -> Result<Next, EvalError> {
        match args.len() {
            0 | 1 => Ok(Next::Return(s.invalid_call_with_arg_range(
                "Monitor",
                &args,
                2,
                usize::MAX,
            ))),
            2 => Self::Evaluation(args, None).read(s, "EvaluationMonitor"),
            _ => Ok(child(
                Expr::call(system_expr("List"), args[2..].to_vec()),
                Self::Syntax(args),
            )),
        }
    }

    fn read(self, s: &mut Session, key: &str) -> Result<Next, EvalError> {
        let explicit = match &self {
            Self::Evaluation(_, opts) | Self::Step(_, opts, _) => opts.as_ref(),
            _ => return Err(crate::runtime::vm::error("invalid monitor option stage")),
        };
        match s.raw_option_value_for_symbol(explicit, &Symbol::system("Monitor"), key) {
            Some((expr, false)) => Ok(child(expr, self)),
            other => self.finish_read(s, other.map(|(expr, _)| expr)),
        }
    }

    fn finish_read(self, s: &mut Session, value: Option<Expr>) -> Result<Next, EvalError> {
        let value = value.filter(|expr| !is_system_symbol_name(expr, "None"));
        match self {
            Self::Evaluation(args, options) => {
                Self::Step(args, options, value).read(s, "StepMonitor")
            }
            Self::Step(args, _, evaluation_monitor) => {
                let index = s.monitor_scopes.len();
                if index == 0 {
                    // A cancelled callback may have left events for its old monitor.
                    s.clear_vm_monitor_events();
                }
                s.push_accounted_monitor_scope(MonitorScope {
                    display_expr: args[1].clone(),
                    evaluation_monitor,
                    step_monitor: value,
                    last_display: None,
                });
                if s.abandonment_active {
                    return Ok(child(args[0].clone(), Self::Body));
                }
                Ok(child(
                    args[1].clone(),
                    Self::DisplayStart(index, args[0].clone()),
                ))
            }
            _ => Err(crate::runtime::vm::error("invalid monitor option return")),
        }
    }

    #[cfg(any(test, feature = "test-continuation-slots"))]
    pub(in crate::runtime) fn count_parked_option(&self) {
        match self {
            Self::Evaluation(_, Some(_)) => super::options::count_snapshot(false),
            Self::Step(_, Some(_), _) => super::options::count_snapshot(true),
            _ => (),
        }
    }

    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        if let Self::Evaluation(_, Some(opts)) | Self::Step(_, Some(opts), _) = self {
            v.visit_vm_capacity(
                opts.capacity(),
                size_of::<crate::runtime::options::SymbolOptionEntry>(),
            );
        }
    }

    pub(in crate::runtime) fn retires_input(&self) -> bool {
        matches!(
            self,
            Self::DisplayStart(..) | Self::DisplayEnd(..) | Self::Event(_)
        )
    }
    pub(in crate::runtime) fn retirement(&self) -> Option<Retirement> {
        match self {
            Self::DisplayStart(..) | Self::Body | Self::DisplayEnd(..) => Some(Retirement::Monitor),
            Self::Event(_) => Some(Retirement::MonitorCallbacks),
            _ => None,
        }
    }

    pub(in crate::runtime) fn resume(
        self,
        s: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> Result<Next, EvalError> {
        match self {
            Self::Syntax(args) => {
                let options = match s.compile_assigned_options_from_resolved(&outcome?) {
                    Ok(opts) => opts,
                    Err(_) => return Ok(Next::Return(s.invalid_call_with_arg_form("Monitor", &args, "expected the optional third argument to be a rule or list of rules in the current first-pass subset"))),
                };
                if options
                    .iter()
                    .any(|(k, _, _)| !matches!(k.name(), "EvaluationMonitor" | "StepMonitor"))
                {
                    return Ok(Next::Return(s.invalid_call_with_arg_form("Monitor", &args, "expected only EvaluationMonitor and StepMonitor option rules in the current first-pass subset")));
                }
                Self::Evaluation(args, Some(options)).read(s, "EvaluationMonitor")
            }
            Self::Evaluation(..) | Self::Step(..) => self.finish_read(s, Some(outcome?)),
            Self::DisplayStart(index, body) => {
                if let Err(error) = render(s, index, outcome) {
                    s.pop_accounted_monitor_scope();
                    return Err(error);
                }
                Ok(child(body, Self::Body))
            }
            Self::Body => {
                if s.abandonment_active {
                    s.pop_accounted_monitor_scope();
                    return outcome.map(Next::Return);
                }
                let Some((index, scope)) = s.monitor_scopes.iter().enumerate().next_back() else {
                    return Err(crate::runtime::vm::error("missing monitor scope"));
                };
                Ok(child(
                    scope.display_expr.clone(),
                    Self::DisplayEnd(index, outcome),
                ))
            }
            Self::DisplayEnd(index, body) => {
                let rendered = render(s, index, outcome);
                s.pop_accounted_monitor_scope();
                rendered?;
                body.map(Next::Return)
            }
            Self::Event(cursor) => {
                if matches!(cursor.stage, EventStage::Display) {
                    if let Err(error) = render(s, cursor.index, outcome) {
                        s.monitor_callbacks_enabled = true;
                        return Err(error);
                    }
                }
                cursor.advance(s)
            }
        }
    }
}

fn render(s: &mut Session, index: usize, result: Result<Expr, EvalError>) -> Result<(), EvalError> {
    if let Ok(value) = result {
        s.emit_monitor_display(index, &value)?;
    }
    Ok(())
}

impl EventCursor {
    pub(in crate::runtime) fn start(s: &mut Session, evaluation: bool) -> Option<Next> {
        let display = s.monitor_scopes.first()?.display_expr.clone();
        s.monitor_callbacks_enabled = false;
        Some(child(
            display,
            Monitor::Event(Self {
                len: s.monitor_scopes.len(),
                index: 0,
                evaluation,
                stage: EventStage::Display,
            }),
        ))
    }
    fn advance(mut self, s: &mut Session) -> Result<Next, EvalError> {
        loop {
            let scope = s
                .monitor_scopes
                .get(self.index)
                .ok_or_else(|| crate::runtime::vm::error("missing event monitor scope"))?;
            let next = match self.stage {
                EventStage::Display => {
                    self.stage = EventStage::Step;
                    scope.step_monitor.clone()
                }
                EventStage::Step => {
                    self.stage = EventStage::Evaluation;
                    scope.evaluation_monitor.clone().filter(|_| self.evaluation)
                }
                EventStage::Evaluation => {
                    self.index += 1;
                    if self.index == self.len {
                        s.monitor_callbacks_enabled = true;
                        return Ok(Next::MonitorEventDone);
                    }
                    self.stage = EventStage::Display;
                    s.monitor_scopes
                        .get(self.index)
                        .map(|scope| scope.display_expr.clone())
                }
            };
            if let Some(expr) = next {
                return Ok(child(expr, Monitor::Event(self)));
            }
        }
    }
}
