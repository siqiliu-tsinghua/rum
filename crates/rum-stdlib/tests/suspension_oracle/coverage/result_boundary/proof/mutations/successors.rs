use super::super::{prepared, slots};
use super::paired;

#[test]
fn fresh_successor_requires_the_actual_slots_and_state() {
    paired(
        prepared::FILE,
        prepared::receiver,
        &[
            (
                "wrong child",
                "type Input = Expr;",
                "type Input = Option<Expr>;",
                "feedback Expr",
            ),
            (
                "wrong output",
                "type Output = Expr;",
                "type Output = Option<Expr>;",
                "feedback Expr",
            ),
            (
                "missing state",
                "state: Mutex<Option<Arc<Prepared>>>,",
                "",
                "feedback payload",
            ),
            (
                "empty history",
                "Mutex::new(Some(state))",
                "Mutex::new(None)",
                "fresh receiver",
            ),
            (
                "stale successor",
                "evaluate(expr, Self::new(state))",
                "evaluate(expr, self.clone())",
                "Continue fresh",
            ),
            (
                "replay answer",
                "live.next(s, answer.take()),",
                "live.next(s, answer.clone()),",
                "Continue fresh",
            ),
            (
                "wrong phase",
                "live.next(s, answer.take()),",
                "live.next(s, None),",
                "Continue fresh",
            ),
        ],
    );
    paired(
        slots::REGISTRY,
        slots::codec,
        &[
            (
                "missing codec",
                "type Mode = ValueMode;",
                "",
                "Expr transport",
            ),
            (
                "rename codec import",
                "pub(super) use rum_core::Expr;",
                "pub(super) use rum_core::Expr as Value;",
                "codec bindings",
            ),
            (
                "erase guard slot",
                "impl Codec for CompiledMatchOutcome {\n    type Mode = LegacyMode;",
                "impl Codec for CompiledMatchOutcome {\n    type Mode = ValueMode;",
                "Expr transport",
            ),
            (
                "erase optional slot",
                "impl Codec for Option<Expr> {\n    type Mode = LegacyMode;",
                "impl Codec for Option<Expr> {\n    type Mode = ValueMode;",
                "Expr transport",
            ),
            (
                "wrong codec",
                "type Mode = ValueMode;",
                "type Mode = LegacyMode;",
                "Expr transport",
            ),
        ],
    );
    paired(
        slots::CHANNEL,
        slots::channel,
        &[(
            "accept state",
            "other => Err(other),\n        }\n    }\n}\n\nimpl<T: LegacyCodec>",
            "_ => Ok(system_expr(\"Null\")),\n        }\n    }\n}\n\nimpl<T: LegacyCodec>",
            "reject state",
        )],
    );
    paired(
        slots::WITNESS,
        slots::witness,
        &[(
            "skip insertion",
            "session.insert_typed_suspension_frame(frame);",
            "",
            "Continue typed",
        )],
    );
    paired(
        slots::ACTION,
        slots::action,
        &[(
            "unrelated successor",
            "TypedFrame<Input = Expr, Output = O>",
            "TypedFrame<Input = Expr>",
            "Continue same",
        )],
    );
}
