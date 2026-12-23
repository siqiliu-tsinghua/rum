use super::*;

fn core_session() -> Session {
    let mut session = Session::new();
    install_core(&mut session);
    session
}

#[test]
fn evaluate_forces_evaluation_inside_held_arguments() {
    let mut session = core_session();

    assert_eq!(
        session
            .eval_text("Evaluate[Identity[1]]")
            .unwrap()
            .value
            .to_string(),
        "1"
    );
    assert_eq!(
        session
            .eval_text("Hold[Evaluate[Identity[1]]]")
            .unwrap()
            .value
            .to_string(),
        "Hold[1]"
    );
}

#[test]
fn sequence_splices_in_non_held_and_ordinary_held_calls() {
    let mut session = core_session();

    assert_eq!(
        session
            .eval_text("f[Sequence[1, 2], 3]")
            .unwrap()
            .value
            .to_string(),
        "f[1, 2, 3]"
    );
    assert_eq!(
        session
            .eval_text("Sequence[1, Sequence[2, 3]]")
            .unwrap()
            .value
            .to_string(),
        "Sequence[1, 2, 3]"
    );
    assert_eq!(
        session
            .eval_text("Hold[Sequence[1, 2], 3]")
            .unwrap()
            .value
            .to_string(),
        "Hold[1, 2, 3]"
    );
    assert_eq!(
        session
            .eval_text("Hold[Evaluate[Sequence[1, 2]], 3]")
            .unwrap()
            .value
            .to_string(),
        "Hold[1, 2, 3]"
    );

    session.eval_text("SetAttributes[h, HoldAll]").unwrap();
    assert_eq!(
        session
            .eval_text("h[Sequence[a, b], Identity[1]]")
            .unwrap()
            .value
            .to_string(),
        "h[a, b, Identity[1]]"
    );

    assert_eq!(
        session
            .eval_text("Reap[Sequence[a, b]]")
            .unwrap()
            .value
            .to_string(),
        "List[a, List[]]"
    );
}
#[test]
fn setattributes_and_clearattributes_control_argument_evaluation() {
    let mut session = core_session();

    assert_eq!(
        session
            .eval_text("SetAttributes[f, HoldFirst]")
            .unwrap()
            .value
            .to_string(),
        "Null"
    );
    assert_eq!(
        session
            .eval_text("f[Identity[1], Identity[2]]")
            .unwrap()
            .value
            .to_string(),
        "f[Identity[1], 2]"
    );

    assert_eq!(
        session
            .eval_text("ClearAttributes[f, HoldFirst]")
            .unwrap()
            .value
            .to_string(),
        "Null"
    );
    assert_eq!(
        session
            .eval_text("f[Identity[1], Identity[2]]")
            .unwrap()
            .value
            .to_string(),
        "f[1, 2]"
    );
}
#[test]
fn setattributes_accepts_symbol_lists_and_combined_hold_attributes() {
    let mut session = core_session();

    session
        .eval_text("SetAttributes[{f, g}, {HoldFirst, HoldRest}]")
        .unwrap();

    assert_eq!(
        session
            .eval_text("Attributes[f]")
            .unwrap()
            .value
            .to_string(),
        "List[HoldAll]"
    );
    assert_eq!(
        session
            .eval_text("Attributes[g]")
            .unwrap()
            .value
            .to_string(),
        "List[HoldAll]"
    );
    assert_eq!(
        session
            .eval_text("g[Identity[1], Identity[2]]")
            .unwrap()
            .value
            .to_string(),
        "g[Identity[1], Identity[2]]"
    );
}

#[test]
fn setattributes_accepts_resolved_attribute_specs() {
    let mut session = core_session();

    session.eval_text("attrs = {HoldFirst, HoldRest}").unwrap();
    session.eval_text("SetAttributes[f, attrs]").unwrap();

    assert_eq!(
        session
            .eval_text("Attributes[f]")
            .unwrap()
            .value
            .to_string(),
        "List[HoldAll]"
    );

    session.eval_text("ClearAttributes[f, attrs]").unwrap();

    assert_eq!(
        session
            .eval_text("Attributes[f]")
            .unwrap()
            .value
            .to_string(),
        "List[HoldAll]"
    );

    session.eval_text("ClearAttributes[f, HoldAll]").unwrap();

    assert_eq!(
        session
            .eval_text("Attributes[f]")
            .unwrap()
            .value
            .to_string(),
        "List[]"
    );
}

#[test]
fn protect_and_unprotect_round_trip_and_leave_attribute_updates_available() {
    let mut session = core_session();

    let protected = session.eval_text("Protect[{f, \"g\"}]").unwrap();
    assert_eq!(protected.value.to_string(), "List[\"f\", \"g\"]");
    assert_eq!(
        session
            .eval_text("Attributes[f]")
            .unwrap()
            .value
            .to_string(),
        "List[Protected]"
    );
    assert_eq!(
        session
            .eval_text("Attributes[g]")
            .unwrap()
            .value
            .to_string(),
        "List[Protected]"
    );

    session.eval_text("Unprotect[f]").unwrap();
    session.eval_text("SetAttributes[f, HoldFirst]").unwrap();
    session.eval_text("Protect[f]").unwrap();
    assert_eq!(
        session
            .eval_text("Attributes[f]")
            .unwrap()
            .value
            .to_string(),
        "List[HoldFirst, Protected]"
    );

    let unprotected = session.eval_text("Unprotect[f]").unwrap();
    assert_eq!(unprotected.value.to_string(), "List[\"f\"]");
    assert_eq!(
        session
            .eval_text("Attributes[f]")
            .unwrap()
            .value
            .to_string(),
        "List[HoldFirst]"
    );
}

#[test]
fn sequencehold_prevents_sequence_splicing() {
    let mut session = core_session();

    session.eval_text("SetAttributes[f, SequenceHold]").unwrap();

    assert_eq!(
        session
            .eval_text("f[Sequence[1, 2], 3]")
            .unwrap()
            .value
            .to_string(),
        "f[Sequence[1, 2], 3]"
    );
}

#[test]
fn holdallcomplete_prevents_evaluate_override_and_sequence_splicing() {
    let mut session = core_session();

    assert_eq!(
        session
            .eval_text(
                "HoldAllComplete[Evaluate[Identity[1]], Unevaluated[Identity[2]], Sequence[3, 4]]",
            )
            .unwrap()
            .value
            .to_string(),
        "HoldAllComplete[Evaluate[Identity[1]], Unevaluated[Identity[2]], Sequence[3, 4]]"
    );
}

#[test]
fn holdallcomplete_blocks_upvalue_application() {
    let mut session = core_session();

    session
        .eval_text("SetAttributes[gate, HoldAllComplete]")
        .unwrap();
    session.eval_text("f /: gate[f[x_Integer]] := x").unwrap();

    assert_eq!(
        session.eval_text("gate[f[7]]").unwrap().value.to_string(),
        "gate[f[7]]"
    );
    assert_eq!(
        session.eval_text("UpValues[f]").unwrap().value.to_string(),
        "List[RuleDelayed[HoldPattern[gate[f[Pattern[x, Blank[Integer]]]]], x]]"
    );
}

#[test]
fn user_defined_holdallcomplete_attribute_holds_all_arguments_completely() {
    let mut session = core_session();

    session
        .eval_text("SetAttributes[f, HoldAllComplete]")
        .unwrap();

    assert_eq!(
        session
            .eval_text("f[Evaluate[Identity[1]], Identity[2], Sequence[3, 4]]")
            .unwrap()
            .value
            .to_string(),
        "f[Evaluate[Identity[1]], Identity[2], Sequence[3, 4]]"
    );
}

#[test]
fn unevaluated_temporarily_preserves_direct_function_arguments() {
    let mut session = core_session();

    assert_eq!(
        session
            .eval_text("Unevaluated[Identity[1]]")
            .unwrap()
            .value
            .to_string(),
        "1"
    );
    assert_eq!(
        session
            .eval_text("Hold[Unevaluated[Identity[1]]]")
            .unwrap()
            .value
            .to_string(),
        "Hold[Identity[1]]"
    );
    assert_eq!(
        session
            .eval_text("Attributes[Unevaluated]")
            .unwrap()
            .value
            .to_string(),
        "List[HoldAllComplete, Protected]"
    );
}

#[test]
fn unevaluated_is_restored_only_when_no_call_stage_consumes_it() {
    let mut session = core_session();
    session.eval_text("q[x_Integer] := hit[x]").unwrap();

    let undefined = session.eval_text("f[Unevaluated[1 + 1]]").unwrap();
    assert!(undefined.messages.is_empty());
    assert_eq!(undefined.value.to_string(), "f[Unevaluated[Plus[1, 1]]]");

    let stable = session.evaluate(undefined.value.clone()).unwrap();
    assert_eq!(stable, undefined.value);
    assert!(session.take_messages().is_empty());

    let nonmatching = session.eval_text("q[Unevaluated[1 + 1]]").unwrap();
    assert!(nonmatching.messages.is_empty());
    assert_eq!(nonmatching.value.to_string(), "q[Unevaluated[Plus[1, 1]]]");
}

#[test]
fn unevaluated_consumers_still_receive_the_raw_unwrapped_argument() {
    let mut session = core_session();
    session.eval_text("g[x_] := HoldComplete[x]").unwrap();
    session.eval_text("u /: h[u] := caught").unwrap();

    for (source, expected) in [
        ("Length[Unevaluated[1 + 1]]", "2"),
        ("Hold[Unevaluated[1 + 1]]", "Hold[Plus[1, 1]]"),
        ("g[Unevaluated[1 + 1]]", "HoldComplete[Plus[1, 1]]"),
        (
            "Function[x, HoldComplete[x]][Unevaluated[1 + 1]]",
            "HoldComplete[Plus[1, 1]]",
        ),
        ("h[Unevaluated[u]]", "caught"),
        ("Unevaluated[1 + 1]", "2"),
    ] {
        let outcome = session.eval_text(source).unwrap();
        assert!(
            outcome.messages.is_empty(),
            "{source}: {:?}",
            outcome.messages
        );
        assert_eq!(outcome.value.to_string(), expected, "{source}");
    }
}

#[test]
fn unevaluated_sequence_splicing_drops_single_position_provenance() {
    let mut session = core_session();

    // Pinned rum contract: once raw Sequence content splices into multiple
    // positions, there is no single argument position where Unevaluated can
    // be restored. This edge is intentionally not asserted as WL parity.
    let outcome = session.eval_text("f[Unevaluated[Sequence[a, b]]]").unwrap();
    assert!(outcome.messages.is_empty());
    assert_eq!(outcome.value.to_string(), "f[a, b]");
}

#[test]
fn holdpattern_preserves_patterns_without_prior_evaluation() {
    let mut session = core_session();
    session.eval_text("f = 1").unwrap();

    assert_eq!(
        session
            .eval_text("MatchQ[Hold[f[7]], Hold[HoldPattern[f[x_Integer]]]]")
            .unwrap()
            .value
            .to_string(),
        "True"
    );
    assert_eq!(
        session
            .eval_text("Hold[f[7]] /. HoldPattern[f[x_Integer]] :> x")
            .unwrap()
            .value
            .to_string(),
        "Hold[7]"
    );
}

#[test]
fn releasehold_releases_supported_hold_wrappers() {
    let mut session = core_session();

    for wrapper in [
        "Hold",
        "HoldForm",
        "HoldFirst",
        "HoldRest",
        "HoldAll",
        "HoldAllComplete",
        "HoldComplete",
    ] {
        let source = format!("ReleaseHold[{wrapper}[Identity[1]]]");
        assert_eq!(
            session.eval_text(&source).unwrap().value.to_string(),
            "1",
            "{source}"
        );
    }
    assert_eq!(
        session
            .eval_text("ReleaseHold[HoldPattern[f[x_Integer]]]")
            .unwrap()
            .value
            .to_string(),
        "f[Pattern[x, Blank[Integer]]]"
    );
    assert_eq!(
        session
            .eval_text("ReleaseHold[HoldPattern[1 + 1]]")
            .unwrap()
            .value
            .to_string(),
        "2"
    );
    assert_eq!(
        session
            .eval_text("ReleaseHold[1 + 1]")
            .unwrap()
            .value
            .to_string(),
        "2"
    );
    assert_eq!(
        session
            .eval_text("ReleaseHold[Hold[Hold[1 + 1]]]")
            .unwrap()
            .value
            .to_string(),
        "Hold[Plus[1, 1]]"
    );
    assert_eq!(
        session
            .eval_text("ReleaseHold[g[Hold[1 + 1]]]")
            .unwrap()
            .value
            .to_string(),
        "g[2]"
    );
    assert_eq!(
        session
            .eval_text("ReleaseHold[{Hold[1 + 1]}]")
            .unwrap()
            .value
            .to_string(),
        "List[2]"
    );
}

#[test]
fn if_evaluates_only_the_selected_branch() {
    let mut session = core_session();

    assert_eq!(
        session
            .eval_text("If[True, Identity[1], x]")
            .unwrap()
            .value
            .to_string(),
        "1"
    );
    assert_eq!(
        session
            .eval_text("If[False, x, Identity[2]]")
            .unwrap()
            .value
            .to_string(),
        "2"
    );
    assert_eq!(
        session.eval_text("If[False, x]").unwrap().value.to_string(),
        "Null"
    );
    assert_eq!(
        session
            .eval_text("If[maybe, Identity[1], Identity[2]]")
            .unwrap()
            .value
            .to_string(),
        "If[maybe, Identity[1], Identity[2]]"
    );
    assert_eq!(
        session
            .eval_text("If[maybe, x, y, Identity[3]]")
            .unwrap()
            .value
            .to_string(),
        "3"
    );
}

#[test]
fn which_evaluates_conditions_in_order() {
    let mut session = core_session();

    assert_eq!(
        session
            .eval_text("Which[False, x, True, Identity[2], True, Identity[3]]")
            .unwrap()
            .value
            .to_string(),
        "2"
    );
    assert_eq!(
        session
            .eval_text("Which[False, x, False, y]")
            .unwrap()
            .value
            .to_string(),
        "Null"
    );
    assert_eq!(
        session
            .eval_text("Which[maybe, Identity[1], True, Identity[2]]")
            .unwrap()
            .value
            .to_string(),
        "Which[maybe, Identity[1], True, Identity[2]]"
    );
}
