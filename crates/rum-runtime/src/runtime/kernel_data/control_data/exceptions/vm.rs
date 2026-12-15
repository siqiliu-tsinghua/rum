use super::*;
use crate::runtime::vm::scope::{Next, Phase, visit_vec};
#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct VmExceptions(HandlerPhase);
impl VmExceptions {
    pub(in crate::runtime) fn start(s: &mut Session, args: &[Expr]) -> Result<Next, EvalError> {
        match args {
            [body, ..] if args.len() <= 2 => {
                let handlers = if let Some(h) = args.get(1) {
                    let Some(handlers) = parse_exception_handlers(h) else {
                        return Ok(Next::Return(s.invalid_call_with_arg_form(
                            "CatchExceptions",
                            args,
                            "handlers must be a List of rules",
                        )));
                    };
                    Some(handlers)
                } else {
                    None
                };
                Ok(Next::Eval(
                    body.clone(),
                    HandlerPhase::Body(handlers).phase(),
                ))
            }
            _ => Ok(Next::Return(s.invalid_call_with_arg_range(
                "CatchExceptions",
                args,
                1,
                2,
            ))),
        }
    }
    pub(in crate::runtime) fn resume(
        self,
        s: &mut Session,
        result: Result<Expr, EvalError>,
    ) -> Result<Next, EvalError> {
        self.0.resume(s, result)
    }
    pub(in crate::runtime) fn matched(
        self,
        s: &mut Session,
        bindings: SymbolExprMap,
        value: Expr,
    ) -> Result<Next, EvalError> {
        if let HandlerPhase::Match(d) = self.0 {
            d.after_test(s, bindings, 0, value)
        } else {
            Err(EvalError::VmError(
                "invalid exception match continuation".into(),
            ))
        }
    }

    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        self.0.visit_capacity(v);
    }
}
impl HandlerPhase {
    fn phase(self) -> Phase {
        Phase::Exceptions(Box::new(VmExceptions(self)))
    }
}
#[derive(rum_derive::FrameRootTrace)]
enum HandlerPhase {
    Body(Option<Vec<ExceptionHandler>>),
    Match(Dispatch),
    Guard(Dispatch, SymbolExprMap, usize),
}
#[derive(rum_derive::FrameRootTrace)]
struct Dispatch {
    exception: Expr,
    payload: Expr,
    types: Vec<String>,
    handlers: Vec<ExceptionHandler>,
    handler: usize,
    ancestor: usize,
}
impl HandlerPhase {
    fn resume(self, s: &mut Session, out: Result<Expr, EvalError>) -> Result<Next, EvalError> {
        match self {
            Self::Body(handlers) => match out {
                Err(EvalError::ExceptionThrown { exception }) => {
                    let Some(handlers) = handlers else {
                        return Ok(Next::Return(exception));
                    };
                    let Some((name, payload)) = exception_parts(&exception) else {
                        return Err(EvalError::ExceptionThrown { exception });
                    };
                    Dispatch {
                        exception,
                        payload,
                        types: s.exception_type_chain(&name),
                        handlers,
                        handler: 0,
                        ancestor: 0,
                    }
                    .advance(s)
                }
                other => other.map(Next::Return),
            },
            Self::Match(_) => Err(EvalError::VmError(
                "exception match requires its bindings".into(),
            )),
            Self::Guard(d, b, i) => d.after_test(s, b, i, out?),
        }
    }
}
impl Dispatch {
    fn advance(mut self, _s: &mut Session) -> Result<Next, EvalError> {
        if self.ancestor == self.types.len() {
            self.handler += 1;
            self.ancestor = 0;
        }
        let Some(h) = self.handlers.get(self.handler) else {
            return Err(EvalError::ExceptionThrown {
                exception: self.exception,
            });
        };
        let candidate = exception_expr(&self.types[self.ancestor], self.payload.clone());
        Ok(Next::MatchException(
            h.pattern.clone(),
            candidate,
            Box::new(VmExceptions(HandlerPhase::Match(self))),
        ))
    }
    fn after_test(
        mut self,
        s: &mut Session,
        b: SymbolExprMap,
        i: usize,
        answer: Expr,
    ) -> Result<Next, EvalError> {
        if !is_system_symbol_name(&answer, "True") {
            self.ancestor += 1;
            return self.advance(s);
        }
        let h = &self.handlers[self.handler];
        if let Some(guard) = h.guards.get(i) {
            let expr = substitute_rule_bindings_for_rhs(guard, &b, true);
            return Ok(Next::Eval(
                expr,
                HandlerPhase::Guard(self, b, i + 1).phase(),
            ));
        }
        Ok(Next::Eval(
            substitute_rule_bindings_for_rhs(&h.rhs, &b, h.rhs_may_splice_without_bindings),
            Phase::Tail,
        ))
    }
}
impl HandlerPhase {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        let handlers = match self {
            Self::Body(None) => return,
            Self::Body(Some(handlers)) => handlers,
            Self::Match(d) => {
                visit_vec(v, &d.types);
                for name in &d.types {
                    v.visit_vm_capacity(name.capacity(), 1);
                }
                &d.handlers
            }
            Self::Guard(d, b, _) => {
                visit_vec(v, &d.types);
                for name in &d.types {
                    v.visit_vm_capacity(name.capacity(), 1);
                }
                v.visit_vm_capacity(b.capacity(), size_of::<(Symbol, Expr)>());
                &d.handlers
            }
        };
        visit_vec(v, handlers);
        for h in handlers {
            v.visit_vm_capacity(h.guards.len(), size_of::<Expr>());
        }
    }
}
