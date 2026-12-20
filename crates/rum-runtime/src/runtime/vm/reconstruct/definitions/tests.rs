use super::*;
use crate::runtime::profiling::logical::{
    AggregateKey, Counts, synchronous::EventKey, test_support,
};
use crate::runtime::test_builtins::session_with_test_control_builtins;
use std::cell::Cell;

mod hits;

thread_local! {
    static SUBVALUE_CLONES: Cell<usize> = const { Cell::new(0) };
}

// Observe the actual candidate! construction site, not the admission decision.
pub(super) fn note_clone(source: Option<RuleApplicationSource>) {
    if source == Some(RuleApplicationSource::SubValue) {
        SUBVALUE_CLONES.set(SUBVALUE_CLONES.get() + 1);
    }
}

#[test]
fn typed_miss_skips_cloning_with_and_without_unrelated_upvalues() {
    for upvalue in [false, true] {
        let mut s = Session::new();
        if upvalue {
            s.eval_request("tag /: other[tag] := unused").unwrap();
        }
        assert_eq!(s.has_up_value_definitions, upvalue);
        s.eval_request("f[1][x_Integer] := x").unwrap();
        s.enable_tracing(true);
        SUBVALUE_CLONES.take();
        let hit = s.eval_request("f[1][7]").unwrap();
        assert_eq!(hit.value, Expr::small_integer(7));
        assert_eq!(SUBVALUE_CLONES.take(), 1, "calibrate on a survivor");
        assert!(hit.trace.iter().any(|event| matches!(
            event,
            TraceEvent::RuleApplied {
                source: RuleApplicationSource::SubValue,
                ..
            }
        )));

        let source = r#"f[1]["x"]"#;
        let miss = s.eval_request(source).unwrap();
        assert_eq!(miss.value, s.lower_text(source).unwrap());
        assert!(miss.messages.is_empty());
        assert!(
            !miss
                .trace
                .iter()
                .any(|event| matches!(event, TraceEvent::RuleApplied { .. }))
        );
        assert_eq!(
            SUBVALUE_CLONES.take(),
            0,
            "typed rejection, upvalue={upvalue}"
        );
    }
}

#[test]
fn conflicting_nested_bindings_skip_cloning_after_shape_admission() {
    let mut s = Session::new();
    s.eval_request("same[x_][x_] := x").unwrap();
    let target = s.lower_text("same[1][2]").unwrap();
    let rule = &s
        .definitions
        .get(&Symbol::new("Global`", "same"))
        .unwrap()
        .sub_values[0];
    assert!(s.definition_lhs_could_match_candidate(&rule.lhs, &rule.matcher, &target));
    SUBVALUE_CLONES.take();
    assert_eq!(s.eval_request("same[1][2]").unwrap().value, target);
    assert_eq!(SUBVALUE_CLONES.take(), 0, "nested rejection");
}

#[test]
fn next_returns_prior_then_skips_rejected_table_entries_once() {
    use RuleApplicationSource::{DownValue, SubValue, UpValue};
    for (head, source) in [("f", DownValue), ("f[1]", SubValue)] {
        let mut s = session_with_test_control_builtins();
        s.eval_request(&format!(
            "tag /: {head}[tag] := first; {head}[0] := ground; \
             {head}[x_Integer] := typed; {head}[x_] := fallback"
        ))
        .unwrap();
        let head = s.lower_text(head).unwrap();
        let args = vec![s.lower_text("tag").unwrap()].into();
        let mut scan = Scan::new(&mut s, head, args, None);
        SUBVALUE_CLONES.take();

        let Some(Next::Check((prior, target))) = scan.next(&s, None, None) else {
            panic!("missing owned prior");
        };
        assert_eq!(prior.source, Some(UpValue));
        assert_eq!(target, scan.normalized);
        assert_eq!(scan.index, 0);
        assert_eq!(SUBVALUE_CLONES.take(), 0);

        // Resume as after a declining upvalue. Only the generic rule survives.
        let Some(Next::Check((rule, target))) = scan.next(&s, None, None) else {
            panic!("missing owned survivor");
        };
        assert_eq!(rule.source, Some(source));
        assert_eq!(rule.identity.symbol, Symbol::new("Global`", "f"));
        assert_eq!(rule.identity.index, 2);
        assert_eq!(target, scan.normalized);
        assert_eq!(scan.index, 3);
        assert_eq!(SUBVALUE_CLONES.take(), usize::from(source == SubValue));
        assert!(scan.next(&s, None, None).is_none());
        assert_eq!(scan.index, 4);
    }
}

#[test]
fn upvalues_precede_typed_then_ordered_generic_subvalues() {
    let mut s = session_with_test_control_builtins();
    s.eval_request(
        "tag /: f[1][tag] := tagged; f[1][x_] := early[x] /; True; \
         f[1][x_] := late[x]; f[1][x_Integer] := typed[x]",
    )
    .unwrap();
    let out = s.eval_request("{f[1][tag], f[1][7], f[1][other]}").unwrap();
    assert_eq!(
        out.value.to_string(),
        "List[tagged, typed[7], early[other]]"
    );
    assert!(out.messages.is_empty());
}

#[test]
fn nested_orderless_head_and_sequence_still_match() {
    let mut s = session_with_test_control_builtins();
    s.eval_request("SetAttributes[h, Orderless]; f[h[x_Symbol, y_Integer]][z_][t__] := {x,y,z,t}")
        .unwrap();
    let out = s.eval_request("f[h[7,a]][8][9,10]").unwrap();
    assert_eq!(out.value.to_string(), "List[a, 7, 8, 9, 10]");
    assert!(out.messages.is_empty());
}

#[test]
fn declining_upvalue_forces_guarded_subvalue_recompilation() {
    let mut s = session_with_test_control_builtins();
    // The upvalue makes h Flat after call preparation. Only a recompiled
    // pattern flattens away h[]; the rebuilt RHS guard must still reject 8.
    s.eval_request(
        "tag /: f[1][tag, v_] := never /; (SetAttributes[h, Flat]; False); \
         f[1][tag, h[h[], x_]] := x /; MatchQ[x, 7]",
    )
    .unwrap();
    let out = s
        .eval_request("{f[1][tag, h[7]], f[1][tag, h[8]]}")
        .unwrap();
    assert_eq!(out.value.to_string(), "List[7, f[1][tag, h[8]]]");
    assert!(out.messages.is_empty());
}

fn counts(key: AggregateKey) -> Counts {
    test_support::epoch()
        .rows()
        .into_iter()
        .find(|(k, _)| *k == key)
        .unwrap_or_else(|| panic!("missing profile row {key:?}"))
        .1
}

#[test]
fn profiled_declines_resume_in_order_and_use_the_live_fallback() {
    let mut s = session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    s.eval_request(
        r#"f[1][x_Integer] := typed;
           f[1][x_] := first /; (InputString["one"]; f[1][y_] := live[y]; SetAttributes[bump, HoldFirst]; False);
           f[1][x_] := second /; (InputString["two"]; False);
           f[1][x_] := stale[x]"#,
    )
    .unwrap();
    let symbol = Symbol::new("Global`", "f");
    let _enabled = test_support::enabled();
    // Snapshot actual dispatch events at each pause: candidates, skips, fast
    // hits/misses, matcher hits/misses, reserved. Only survivors open matches.
    let dispatch = || {
        let key = EventKey::Dispatch {
            kind: "sub_value",
            symbol,
            source: None,
        };
        test_support::epoch()
            .event_rows()
            .into_iter()
            .find(|(k, _)| *k == key)
            .unwrap_or_else(|| panic!("missing dispatch row {key:?}"))
            .1
            .vector
    };
    let stage = AggregateKey::Runtime {
        phase: "call.stage.sub_values",
        source: None,
    };
    let matcher = AggregateKey::Runtime {
        phase: "sub_values.compiled_matcher",
        source: None,
    };
    let miss = s.eval_request("f[2][a]").unwrap();
    assert_eq!(miss.value.to_string(), "f[2][a]");
    assert_eq!(dispatch(), [4, 4, 0, 0, 0, 0, 0]);
    assert_eq!(counts(stage).none, 1);

    let one = s.eval_request("f[1][a]").unwrap_err();
    assert_eq!(
        one.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("one")
        }
    );
    assert_eq!(dispatch(), [6, 5, 0, 0, 0, 0, 0]);
    assert_eq!(counts(matcher).open, 1);
    let two = s.resume_eval_request_with_input("no").unwrap_err();
    assert_eq!(
        two.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("two")
        }
    );
    let second = &s.definitions.get(&symbol).unwrap().sub_values[2];
    assert_ne!(second.matcher_attribute_revision, s.attribute_revision);
    assert_eq!(dispatch(), [7, 5, 0, 0, 0, 1, 0]);
    assert_eq!((counts(matcher).ok, counts(matcher).open), (1, 1));

    let done = s.resume_eval_request_with_input("no").unwrap();
    assert_eq!(done.value.to_string(), "live[a]");
    assert!(done.messages.is_empty());
    assert_eq!(dispatch(), [8, 5, 0, 0, 1, 2, 0]);
    assert_eq!(counts(matcher).ok, 3);
    assert_eq!((counts(stage).some, counts(stage).none), (1, 1));
    let selected = AggregateKey::Definition {
        kind: "sub_value_rhs_eval",
        symbol,
        index: 3,
    };
    assert_eq!(counts(selected).some, 1);
    Session::logical_profile_test_assert_quiescent();
}
