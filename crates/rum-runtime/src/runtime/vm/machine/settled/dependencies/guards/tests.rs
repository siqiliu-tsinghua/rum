use super::*;
use crate::runtime::{
    test_builtins::{
        register_test_arithmetic_builtins, register_test_first_builtin,
        session_with_test_control_builtins,
    },
    vm::machine::probe::with_turn_observer,
};
use std::{cell::Cell, rc::Rc};

thread_local! {
    static VISITS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn visited() {
    VISITS.set(VISITS.get() + 1);
}

#[test]
fn settled_selection_only_searches_suspended_callers_once() {
    for (source, result, expected) in [
        ("g[24]", "0", None),
        ("{First[{1}],g[24]}", "List[1, 0]", Some(false)),
        ("{g[24],First[{1}]}", "List[0, 1]", Some(false)),
        ("First[{g[24]}]", "0", Some(true)),
        ("Part[{1},g[24]+1]", "1", Some(true)),
    ] {
        let mut s = session_with_test_control_builtins();
        register_test_arithmetic_builtins(&mut s);
        register_test_first_builtin(&mut s);
        s.eval_request("go=True;g[0]:=0;g[x_Integer]/;go:=g[x-1]")
            .unwrap();
        VISITS.set(0);
        let saw_prefix = Rc::new(Cell::new(false));
        let seen = saw_prefix.clone();
        let answer = with_turn_observer(
            Box::new(move |m, s| {
                let depth = m.trace_depth(s);
                assert_eq!(m.trace_depth(s), depth);
                for frame in &m.frames {
                    if let Frame::Code(code) = frame {
                        if let Some(pending) = code.callers.selector() {
                            assert!(code.callers.depth().is_some());
                            assert_eq!(Some(pending), expected, "{source}");
                            seen.set(true);
                        }
                    }
                }
                let live = m.state.as_ref().and_then(|st| st.settled.as_ref());
                if expected != Some(true) {
                    assert!(live.is_none(), "{source}");
                }
                Ok(())
            }),
            || s.eval_request(source),
        )
        .unwrap();
        assert_eq!(answer.value.to_string(), result);
        assert_eq!(saw_prefix.get(), expected.is_some(), "{source}");
        let visits = VISITS.get();
        if expected.is_some() {
            // One or two callers per level plus the immediate non-code
            // frames. Scanning from scratch visits 24 squared parents.
            assert!((24..=6 * 24).contains(&visits), "{source} {visits}");
        } else {
            assert_eq!(visits, 0);
        }
    }
}

#[test]
fn settled_selection_cache_excludes_the_current_operand() {
    // The same block can move from an ordinary argument to a Part
    // operand and back. Only the suspended outer PCs may be reused.
    for (source, expected) in [
        (
            "{g[0],Quiet[Part[{{7}},f[1],(flag=True;1)]],g[2]}",
            "List[0, 7, 2]",
        ),
        (
            "{g[0],Quiet[First[h[],2,Evaluate[(flag=True;3)]]],g[2]}",
            "List[0, First[List[1], 2, 3], 2]",
        ),
    ] {
        let mut s = session_with_test_control_builtins();
        register_test_arithmetic_builtins(&mut s);
        register_test_first_builtin(&mut s);
        s.eval_request("go=True;g[x_]/;go:=x;f[x_]/;flag:=1;h[]/;flag:={1}")
            .unwrap();
        let result = s.eval_request(source).unwrap();
        assert!(result.messages.is_empty(), "{source}");
        assert_eq!(result.value.to_string(), expected, "{source}");
    }
}

#[test]
fn settled_selection_empty_guard_can_nest_or_decline_without_reads() {
    let s = session_with_test_control_builtins();
    let mut tests = Watches::default();
    tests.start(3);
    tests.start(3);
    assert!(matches!(tests, Watches::Pending(3)));
    assert!(tests.observe(2).is_empty());
    assert!(finish(&mut tests, &s, 4).is_none());
    assert!(finish(&mut tests, &s, 3).unwrap().is_empty());
    assert!(tests.is_empty());
    tests.start(3);
    tests.start(5);
    assert_eq!(tests.observe(5).len(), 2);
    leave(&mut tests, 4);
    assert!(finish(&mut tests, &s, 5).is_none());
    assert!(finish(&mut tests, &s, 3).unwrap().is_empty());
    assert!(tests.is_empty());
}
