use super::*;
use crate::runtime::native_stack_guard::native_stack_exhausted;

use std::time::Instant;

pub(in crate::runtime) mod call;

mod stability;

mod symbol;

const INTERRUPT_POLL_MASK: u64 = 1023;

impl Session {
    #[cold]
    #[inline(never)]
    pub(in crate::runtime) fn native_stack_budget_exhausted(&self) -> bool {
        let stack_marker = 0_u8;
        let current_addr = (&stack_marker as *const u8) as usize;
        native_stack_exhausted(current_addr, self.resource_limits.native_stack_limit)
    }

    #[cold]
    #[inline(never)]
    pub(in crate::runtime) fn poll_host_interrupt_if_due(&mut self) -> Result<(), EvalError> {
        self.interrupt_poll_counter = self.interrupt_poll_counter.wrapping_add(1);
        if self.interrupt_poll_counter & INTERRUPT_POLL_MASK != 0 {
            return Ok(());
        }
        if self.active_accepted_request_is_cancelled() {
            return Err(EvalError::Cancelled);
        }
        if let Some(deadline) = self.eval_deadline {
            if Instant::now() >= deadline {
                return Err(EvalError::TimeConstraintExceeded);
            }
        }
        Ok(())
    }

    pub(super) fn evaluate_atom_fast_path(&mut self, expr: Expr) -> Result<Expr, EvalError> {
        let kind = EvaluateAtomFastPathKind::classify(self, &expr);
        let runtime_profile_total =
            runtime_path_timing_start_adopted(self, "evaluate_atom_fast_path.total");
        let runtime_profile_kind = runtime_path_timing_start_adopted(self, kind.profile_name());
        let result = match kind {
            EvaluateAtomFastPathKind::StableSymbol | EvaluateAtomFastPathKind::Atom => Ok(expr),
            EvaluateAtomFastPathKind::UnstableSymbol | EvaluateAtomFastPathKind::Call => {
                self.evaluate(expr)
            }
        };
        record_profile_runtime_path_timing_adopted(self, runtime_profile_kind, &result);
        record_profile_runtime_path_timing_adopted(self, runtime_profile_total, &result);
        result
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EvaluateAtomFastPathKind {
    StableSymbol,
    UnstableSymbol,
    Atom,
    Call,
}

impl EvaluateAtomFastPathKind {
    fn classify(session: &mut Session, expr: &Expr) -> Self {
        match expr {
            Expr::Atom(Atom::Symbol(symbol))
                if session.symbol_is_atom_evaluation_stable(symbol) =>
            {
                Self::StableSymbol
            }
            Expr::Atom(Atom::Symbol(_)) => Self::UnstableSymbol,
            Expr::Atom(_) => Self::Atom,
            Expr::Call { .. } => Self::Call,
        }
    }

    fn profile_name(self) -> &'static str {
        match self {
            Self::StableSymbol => "evaluate_atom_fast_path.stable_symbol",
            Self::UnstableSymbol => "evaluate_atom_fast_path.unstable_symbol",
            Self::Atom => "evaluate_atom_fast_path.atom",
            Self::Call => "evaluate_atom_fast_path.call",
        }
    }
}
