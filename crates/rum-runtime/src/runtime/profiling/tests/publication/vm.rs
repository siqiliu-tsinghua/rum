//! The order comes from allocation of real records, before any completion.
//! Check it separately from the public, key-sorted snapshot at each boundary.
use super::{
    decode::{Key, Snapshot},
    native,
    support::{self, Flags},
};
use crate::runtime::{
    Session, SessionRequestError, Symbol,
    profiling::{
        logical::{AggregateKey, epoch, observe},
        tests::engine_support,
    },
};
use std::collections::BTreeSet;

mod arguments;
mod handoff;
mod selection;

type Path = Vec<(usize, AggregateKey)>;

fn check_path(snapshot: &Snapshot, entries: Vec<observe::Entry>) -> Path {
    let mut active = Vec::new();
    let mut ids = BTreeSet::new();
    let mut path = Vec::new();
    for entry in entries {
        assert_eq!(Some(entry.epoch.0), snapshot.epoch);
        assert!(ids.insert(entry.record), "replayed {entry:?}");
        active.truncate(entry.depth - 1);
        assert_eq!(
            entry.depth,
            active.len() + 1,
            "missing parent for {entry:?}"
        );
        assert_eq!(
            active.last().copied(),
            entry.parent,
            "wrong parent for {entry:?}"
        );
        active.push(entry.record);
        path.push((entry.depth, entry.key));
    }
    path
}

fn trial(
    mode: &str,
    setup: &str,
    subject: &str,
    replies: &[(&str, &str)],
    value: &str,
    queued: bool,
) -> (Path, Snapshot) {
    let lease = engine_support::enabled();
    let mut s = Session::new_suspension_vm();
    assert!(s.vm_pause_handle().is_some());
    if !setup.is_empty() {
        let _off = Flags::mode("disabled");
        s.eval_request(setup).unwrap();
    }
    let _flags = Flags::mode(mode);
    epoch::reset_for_lease(lease.lease());
    if queued {
        for &(_, answer) in replies {
            s.queue_input_response(answer);
        }
    }
    let (response, calls) = observe::capture(|| {
        let mut result = s.eval_request(subject);
        if !queued {
            for &(prompt, answer) in replies {
                let wait = result.unwrap_err();
                assert!(
                    matches!(wait.error,SessionRequestError::InputRequired{ref request} if request.prompt==prompt),
                    "{subject} {wait:?}"
                );
                assert_eq!(engine_support::active(), 0, "parked segment");
                let paused = support::observe(prompt);
                if mode != "disabled" {
                    assert_eq!(paused.validity, "valid");
                    assert_eq!(paused.faults, 0);
                    assert!(paused.rows.values().any(|r| r.accounting[0] > 0));
                }
                result = s.resume_eval_request_with_input(answer);
            }
        }
        result.unwrap()
    });
    assert_eq!(response.termination, None);
    assert_eq!(
        response.value,
        s.lower_text(value).unwrap(),
        "{subject} in {mode}"
    );
    assert!(s.pending_input_request().is_none());
    assert_eq!(engine_support::active(), 0);
    if mode == "disabled" {
        assert!(calls.is_empty(), "disabled admitted {calls:?}");
    }
    let snapshot = support::observe(subject);
    assert_eq!(snapshot.mode, support::mode_token(mode));
    assert_eq!(snapshot.faults, 0);
    if mode == "disabled" {
        assert!(snapshot.rows.is_empty());
    } else {
        assert_eq!(snapshot.validity, "valid");
        assert!(!calls.is_empty());
        for (k, v) in &snapshot.rows {
            assert_eq!(v.accounting, [0; 3], "{subject} {k:?}");
        }
    }
    let path = check_path(&snapshot, calls);
    Session::logical_profile_test_assert_quiescent();
    (path, snapshot)
}

fn pair(
    mode: &str,
    setup: &str,
    subject: &str,
    replies: &[(&str, &str)],
    value: &str,
) -> (Path, Snapshot) {
    let (path, rows) = trial(mode, setup, subject, replies, value, false);
    if !replies.is_empty() {
        let (direct, other) = trial(mode, setup, subject, replies, value, true);
        assert_eq!(direct, path, "{subject} changed admission order on wake");
        let logical = |snap: &Snapshot| {
            snap.rows
                .iter()
                .filter(|(key, _)| {
                    matches!(
                        key,
                        Key::Runtime(..)
                            | Key::Definition(..)
                            | Key::Builtin(..)
                            | Key::Dispatch(..)
                            | Key::Rhs(..)
                    )
                })
                .map(|(k, v)| (k.clone(), v.vector.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            logical(&rows),
            logical(&other),
            "{subject} changed outcomes on wake"
        );
    }
    (path, rows)
}

fn phases(path: &Path, prefix: &str) -> Vec<&'static str> {
    path.iter()
        .filter_map(|(_, k)| match k {
            AggregateKey::Runtime { phase, .. } if phase.starts_with(prefix) => Some(*phase),
            _ => None,
        })
        .collect()
}

fn stores_and_control(mode: &str) {
    let (path, rows) = pair(
        mode,
        "",
        r#"f[Input["lhs"]]=Input["rhs"]"#,
        &[("rhs", "9"), ("lhs", "2")],
        "9",
    );
    let (destructure, accepted) = pair(
        mode,
        "",
        r#"{a,b}={Input["a"],Input["b"]}"#,
        &[("a", "6"), ("b", "7")],
        "{6,7}",
    );
    let (literal, _) = pair(mode, "", "a=2", &[], "2");
    let (rule, _) = pair(mode, "", "1->3", &[], "1->3");
    let (increment, _) = pair(mode, "x=3", "x++", &[], "3");
    let (module, _) = pair(
        mode,
        "",
        r#"Module[{x=Input["init"]},Input["body"]+x]"#,
        &[("init", "3"), ("body", "9")],
        "12",
    );
    let (function, _) = pair(
        mode,
        "",
        r#"Function[Input["arg"]+#][5]"#,
        &[("arg", "4")],
        "9",
    );
    let (thread, threaded) = pair(mode, "", "Plus[{1,2},3]", &[], "{4,5}");
    if mode == "disabled" {
        return;
    }
    let set = [
        "set.rhs.evaluate",
        "set.rhs.suspend",
        "set.finish",
        "set.try_list_destructuring",
        "set.try_association_lvalue",
        "set.prepare_lhs",
    ];
    assert_eq!(phases(&path, "set."), set);
    assert_eq!(phases(&destructure, "set."), set[..4]);
    assert_eq!(phases(&literal, "set."), set[..3]);
    for (p, op) in [
        (&literal, "Set"),
        (&rule, "Rule"),
        (&increment, "Increment"),
    ] {
        assert_eq!(phases(p, "call.stage.").len(), 1, "{op}");
        if matches!(mode, "all" | "timing") {
            assert_eq!(p.iter().filter(|(_,k)| matches!(k, AggregateKey::Builtin{symbol,..} if symbol.is_system_name(op))).count(),1,"{op}");
        }
    }
    let runtime = |key: &str| Key::Runtime(key.into(), None);
    assert_eq!(rows.rows[&runtime(set[3])].vector, [1, 1, 0, 0, 1, 0, 0]);
    assert_eq!(
        accepted.rows[&runtime(set[3])].vector,
        [1, 1, 0, 1, 0, 0, 0]
    );
    assert_eq!(
        phases(&module, "module."),
        [
            "module.eval.total",
            "module.resume_initializers",
            "module.initializer.evaluate",
            "module.body.evaluate"
        ]
    );
    assert_eq!(
        phases(&function, "call.stage.function"),
        ["call.stage.function"]
    );
    assert_eq!(phases(&function, "function."), ["function.apply.evaluate"]);
    assert_eq!(
        phases(&thread, "call.stage.listable"),
        ["call.stage.listable"]
    );
    assert_eq!(
        threaded.rows[&runtime("call.stage.listable")].vector,
        [1, 1, 0, 1, 0, 0, 0]
    );
}

macro_rules! suite {
    ($($mode:ident),*) => {
        $(#[test]
        fn $mode() {
            let mode=stringify!($mode);
            arguments::check(mode);
            selection::check(mode);
            stores_and_control(mode);
        })*
    };
}

suite!(disabled, lexical, timing, cache, all);
