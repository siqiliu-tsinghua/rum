use super::support::{assert_leaf_rows, defined_session, row};
use crate::runtime::profiling::logical::test_support;
use crate::runtime::{EvalError, Session};

#[test]
fn lp03_leaf_phases_close_on_completed_evaluation() {
    let mut session = defined_session("f[x_] := x");
    let _enabled = test_support::enabled();
    assert_eq!(session.eval_text("f[1]").unwrap().value.to_string(), "1");
    assert_leaf_rows(&Session::logical_profile_test_rows());
}

#[test]
fn lp03_inner_symbol_and_atom_close() {
    use crate::runtime::profiling::logical::{AggregateKey, Call, Outcome, PhaseKey, Policy};
    let mut session = defined_session("x = 2");
    let _enabled = test_support::enabled();
    assert_eq!(
        session.eval_text("f[x,1]").unwrap().value.to_string(),
        "f[2, 1]"
    );
    // Stable operands complete through the VM fast path. Also exercise
    // successful close of the retired inner-atom key independently.
    let atom = Call::start(
        &session,
        AggregateKey::Runtime {
            phase: PhaseKey::EvaluateInnerUnstableAtom.name(),
            source: None,
        },
        Policy::Expr,
    )
    .unwrap();
    atom.finish(Outcome::Ok);
    let rows = Session::logical_profile_test_rows();
    assert!(row(&rows, "evaluate_inner_unstable.symbol")[1] > 0);
    assert_eq!(row(&rows, "evaluate_inner_unstable.atom")[1], 1);
    assert!(row(&rows, "evaluate_atom_fast_path.atom")[1] > 0);
    Session::logical_profile_test_assert_quiescent();
}

#[test]
fn lp03_leaf_phases_close_after_resume() {
    let mut session = defined_session("f[x_] := x");
    let _enabled = test_support::enabled();
    assert_eq!(session.eval_text("f[0]").unwrap().value.to_string(), "0");
    assert!(matches!(
        session.eval_text("f[InputString[\"prompt\"]]"),
        Err(EvalError::InputRequired { .. })
    ));
    assert_eq!(
        session
            .resume_suspended_evaluation("reply")
            .unwrap()
            .to_string(),
        "\"reply\""
    );
    assert!(Session::logical_profile_test_pauses() > 0);
    assert_leaf_rows(&Session::logical_profile_test_rows());
}

#[test]
fn lp03_argument_total_closes_each_pause() {
    let mut session = defined_session("f[x_, y_] := x");
    let _enabled = test_support::enabled();
    assert_eq!(session.eval_text("f[0, 1]").unwrap().value.to_string(), "0");
    assert!(matches!(
        session.eval_text("f[InputString[\"first\"], InputString[\"second\"]]"),
        Err(EvalError::InputRequired { .. })
    ));
    assert!(matches!(
        session.resume_suspended_evaluation("one"),
        Err(EvalError::InputRequired { .. })
    ));
    assert_eq!(
        session
            .resume_suspended_evaluation("two")
            .unwrap()
            .to_string(),
        "\"one\""
    );
    let rows = Session::logical_profile_test_rows();
    assert_leaf_rows(&rows);
    assert_eq!(row(&rows, "prepare_arguments.total")[0], 4);
    assert_eq!(row(&rows, "prepare_arguments.evaluate_arg")[0], 6);
    assert_eq!(row(&rows, "call.stage.prepare_arguments")[0], 4);
}

#[test]
fn lp03_adopted_site_table_is_exact() {
    let expected = std::collections::BTreeSet::from([
        "evaluate.total",
        "evaluate.once_unstable",
        "evaluate_inner_unstable.total",
        "evaluate_inner_unstable.symbol",
        "evaluate_inner_unstable.call",
        "evaluate_inner_unstable.atom",
        "evaluate_atom_fast_path.total",
        "evaluate_atom_fast_path.stable_symbol",
        "evaluate_atom_fast_path.unstable_symbol",
        "evaluate_atom_fast_path.atom",
        "evaluate_atom_fast_path.call",
        "evaluate_call.total",
        "evaluate_call.head_eval",
        "evaluate_call.resume_after_head",
        "evaluate_call.dispatch",
        "call.stage.special_form",
        "call.stage.prepare_arguments",
        "call.stage.listable",
        "call.stage.up_values",
        "call.stage.down_values",
        "call.stage.sub_values",
        "call.stage.ordinary_builtin",
        "call.stage.function",
        "prepare_arguments.total",
        "prepare_arguments.evaluate_arg",
        "definition.rhs.total",
        "definition.rhs.evaluate",
        "down_values.direct_default_lookup",
        "down_values.compiled_matcher",
        "sub_values.compiled_matcher",
        "set.rhs.evaluate",
        "set.rhs.suspend",
        "set.finish",
        "set.try_list_destructuring",
        "set.try_association_lvalue",
        "set.prepare_lhs",
        "while.test.evaluate",
        "while.test.suspend",
        "while.body.evaluate",
        "while.body.suspend",
        "compound.item.evaluate",
        "compound.item.suspend",
        "function.apply.evaluate",
        "catch.eval.total",
        "catch.body.evaluate",
        "catch.resume_after_body",
        "module.eval.total",
        "module.resume_initializers",
        "module.initializer.evaluate",
        "module.body.evaluate",
    ]);
    let actual = super::PhaseKey::ALL
        .iter()
        .map(|key| key.name())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(actual, expected);
    for key in super::PhaseKey::ALL {
        assert_eq!(super::PhaseKey::from_name(key.name()), Some(key));
    }
}
