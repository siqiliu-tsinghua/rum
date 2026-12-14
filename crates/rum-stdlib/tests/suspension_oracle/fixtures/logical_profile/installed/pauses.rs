//! InputRequired is local to a silently retained record. Pause telemetry
//! includes the explicit observers in its subtree (Totals::child). Stepping
//! detaches segments without any input notification.
use super::Session;

fn input_observer(mode: &str) -> u64 {
    u64::from(matches!(mode, "timing" | "all"))
}

pub(super) fn parked(mode: &str, at_second: bool) {
    let waits = if mode == "disabled" {
        0
    } else {
        1 + u64::from(at_second)
    };
    assert_eq!(
        Session::logical_profile_test_input_required_for("down_value_rhs_eval"),
        waits,
        "selected rule input count"
    );
    // Each wait crosses two Set ranges, three Module ranges and the
    // optional Input builtin. The second also crosses two compound ranges.
    let additional = u64::from(at_second && mode != "disabled") * 2;
    let pauses = waits * (2 + 3 + input_observer(mode)) + additional;
    assert_eq!(
        Session::logical_profile_test_pauses_for("set.rhs.evaluate"),
        pauses,
        "assignment input count"
    );
}

pub(super) fn terminal(name: &str, mode: &str, waiting: bool) {
    let enabled = mode != "disabled" && waiting;
    let count = |n| if enabled { n } else { 0 };
    let input = input_observer(mode);
    let suspend = 1 + input;
    let evaluate = 1 + suspend;
    let expected: &[(&str, u64)] = match name {
        "definition" => {
            for phase in [
                "down_value_rhs_eval",
                "definition.rhs.total",
                "definition.rhs.evaluate",
            ] {
                assert_eq!(
                    Session::logical_profile_test_input_required_for(phase),
                    count(1),
                    "{name} {mode} {phase} input"
                );
            }
            &[
                ("definition.rhs.evaluate", input),
                ("definition.rhs.total", input),
            ]
        }
        "function" => &[("function.apply.evaluate", 1 + input)],
        "Plus" | "Total" => {
            // The outer argument enclosing a list stays live over both
            // waits. Its two children each retain one input notification.
            let sites = if name == "Plus" { 2 } else { 4 };
            assert_eq!(
                Session::logical_profile_test_input_required_for("prepare_arguments.evaluate_arg"),
                count(sites),
                "{name} {mode} argument waits"
            );
            &[("prepare_arguments.evaluate_arg", sites * input)]
        }
        "while" => &[
            ("while.test.evaluate", 2 * evaluate),
            ("while.test.suspend", 2 * suspend),
            ("while.body.evaluate", evaluate),
            ("while.body.suspend", suspend),
        ],
        // Both reads cross Catch.total, Catch.body and a compound item.
        "catch" => &[
            ("catch.eval.total", 2 * (2 + evaluate)),
            ("catch.body.evaluate", 2 * (1 + evaluate)),
            ("catch.resume_after_body", 0),
        ],
        "compound" => &[
            ("compound.item.evaluate", 2 * evaluate),
            ("compound.item.suspend", 2 * suspend),
        ],
        _ => panic!("unknown pause fixture {name}"),
    };
    for &(phase, n) in expected {
        assert_eq!(
            Session::logical_profile_test_pauses_for(phase),
            count(n),
            "{name} {mode} {phase} pauses"
        );
    }
    if !enabled {
        assert_eq!(
            Session::logical_profile_test_pauses(),
            0,
            "{name} {mode} spurious wait"
        );
    }
}
