//! Each test is also the designated observer of one mutation in
//! scripts/check-settled-selections.py. Keep failures distinguishable.
use super::exercise;

#[test]
fn settled_selection_hidden_dispatch() {
    exercise("witnesses::settled_selection_hidden_dispatch", |run| {
        run.check(
            "Off[First::nofirst];First[LazyTake[LazyRange[],0]]",
            "First[List[]]",
            (0, 1),
            &[],
            &[],
        );
    });
}

#[test]
fn settled_selection_wrapper_capture() {
    exercise("witnesses::settled_selection_wrapper_capture", |run| {
        run.check(
            r#"EvaluationData[Quiet[{1}[[3]]],"Messages"]"#,
            "List[]",
            (1, 0),
            &[],
            &[],
        );
    });
}

#[test]
fn settled_selection_two_list_positions() {
    exercise("witnesses::settled_selection_two_list_positions", |run| {
        run.check(
            "{Quiet[{1}[[3]]],{1}[[3]]}",
            "List[Part[List[1], 3], Part[List[1], 3]]",
            (2, 0),
            &["Part::partw"],
            &[],
        );
    });
}

#[test]
fn settled_selection_sibling_definition() {
    exercise("witnesses::settled_selection_sibling_definition", |run| {
        run.check("{Quiet[{1}[[idx]]],idx=1}", "List[1, 1]", (2, 0), &[], &[]);
    });
}
