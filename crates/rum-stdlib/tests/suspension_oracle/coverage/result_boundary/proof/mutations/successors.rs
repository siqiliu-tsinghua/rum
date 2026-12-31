use super::super::{prepared, slots};
use super::paired;

#[test]
fn fresh_successor_requires_the_actual_slots_and_state() {
    // A wake makes a fresh turn for the saved operation. The binding, the
    // per-step route and the single successor handoff are all mandatory.
    let successor = concat!(
        "                    let successor = match turn.as_ref() {\n",
        "                        Some(turn) => {\n",
        "                            match s.transfer_retained_cursor(turn, state, FeedbackAnswer::new) {\n",
        "                                Ok(successor) => successor,\n",
        "                                Err(error) => return TypedAction::complete(Err(error)),\n",
        "                            }\n",
        "                        }\n",
        "                        None => FeedbackAnswer::new(state),\n",
        "                    };",
    );
    let reestablish = concat!(
        "        let turn = if state.name.name() == \"FoldList\" {\n",
        "            match s.reestablish_retained_cursor(&state) {\n",
        "                Ok(turn) => Some(turn),\n",
        "                Err(error) => return TypedAction::complete(Err(error)),\n",
        "            }\n",
        "        } else {\n",
        "            None\n",
        "        };",
    );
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
                "missing turn",
                "Ok(turn) => Some(turn),",
                "Ok(turn) => None,",
                "Continue fresh",
            ),
            (
                "empty history",
                "Mutex::new(Some(state))",
                "Mutex::new(None)",
                "fresh receiver",
            ),
            (
                "stale successor",
                successor,
                "                        let successor = self.clone();",
                "Continue fresh",
            ),
            (
                "replay answer",
                "live.next(s, answer.take(), route),",
                "live.next(s, answer.clone(), route),",
                "Continue fresh",
            ),
            (
                "wrong phase",
                "live.next(s, answer.take(), route),",
                "live.next(s, None, route),",
                "Continue fresh",
            ),
            ("skipped reestablish", reestablish, "", "Continue fresh"),
            (
                "wrong route",
                "Some(turn) => EditRoute::Saved(turn),",
                "Some(turn) => EditRoute::Vm,",
                "Continue fresh",
            ),
            (
                "lost turn",
                successor,
                "let successor = FeedbackAnswer::new(state);",
                "Continue fresh",
            ),
            (
                "wrong saved operation",
                "state.name.name() == \"FoldList\"",
                "state.name.name() == \"Fold\"",
                "Continue fresh",
            ),
            (
                "unreviewed successor builder",
                "turn, state, FeedbackAnswer::new)",
                "turn, state, |s| FeedbackAnswer::new(s))",
                "closure in FeedbackAnswer::resume",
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
