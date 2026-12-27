use super::LP660_NESTED;
use crate::runtime::profiling::logical::{
    AggregateKey, Call, Outcome, Policy, segments, test_support,
};
use crate::runtime::{BuiltinSpec, EvalError, Expr, MemoryGrowthContract, Session, SharedArgs};
use std::sync::{Arc, atomic::Ordering};

pub(super) fn row(rows: &[(String, [u64; 10])], phase: &str) -> [u64; 10] {
    rows.iter()
        .find(|(key, _)| key.contains(&format!("phase: \"{phase}\"")))
        .map(|(_, counts)| *counts)
        .unwrap_or_else(|| panic!("missing {phase}: {rows:?}"))
}

pub(super) fn assert_leaf_rows(rows: &[(String, [u64; 10])]) {
    for phase in [
        "evaluate_inner_unstable.total",
        "evaluate_inner_unstable.call",
        "evaluate_atom_fast_path.total",
        "evaluate_call.head_eval",
        "call.stage.prepare_arguments",
        "prepare_arguments.total",
        "prepare_arguments.evaluate_arg",
    ] {
        let counts = row(rows, phase);
        assert_eq!(
            counts[0],
            counts[1] + counts[2],
            "{phase}: {counts:?}; rows={rows:?}"
        );
        assert!(counts[1] > 0, "{phase}: {counts:?}; rows={rows:?}");
    }
    for (key, counts) in rows {
        assert_eq!(counts[8], 0, "{key}: {counts:?}");
        assert_eq!(counts[9], 0, "{key}: {counts:?}");
        if key.contains("phase: \"call.stage.") {
            assert_eq!(counts[3] + counts[4], counts[1], "{key}: {counts:?}");
        }
    }
    assert!(row(rows, "call.stage.prepare_arguments")[4] > 0);
    Session::logical_profile_test_assert_quiescent();
    assert_eq!(test_support::active(), 0);
}

pub(super) fn defined_session(definition: &str) -> Session {
    let mut session = Session::new();
    session.eval_text(definition).unwrap();
    session
}

// Disposable brief-657 context equivalence probes, identical on both arms.
fn lp657_match(session: &Session, label: &str) {
    let control = Arc::clone(&session.request_interrupt_control.borrow());
    let inherited = segments::owner(&control);
    let key = AggregateKey::Runtime {
        phase: "function.apply.evaluate",
        source: None,
    };
    let expected = Call::start(session, key, Policy::Expr).expect("sessionful start");
    let reference = expected.inner.epoch.inspect(expected.inner.record).unwrap();
    assert!(Arc::ptr_eq(&reference.0.control, &control));
    eprintln!(
        "LP657 RECORD {label} reference: key={key:?} control=session generation={} root={} parent={:?}",
        reference.0.generation, reference.0.root, reference.1
    );
    expected.finish(Outcome::Ok);
    let actual = Call::start_from_active(key, Policy::Expr)
        .expect("session-free start must reproduce the sessionful owner-or-root rule");
    let observed = actual.inner.epoch.inspect(actual.inner.record).unwrap();
    assert!(
        Arc::ptr_eq(&observed.0.control, &control),
        "{label}: wrong session control"
    );
    assert_eq!(
        observed.0.generation, reference.0.generation,
        "{label}: generation"
    );
    assert_eq!(observed.1, reference.1, "{label}: parent");
    if let Some((_, parent_owner, parent)) = inherited {
        assert!(observed.0.same(&parent_owner));
        assert_eq!(observed.1, Some(parent));
    } else {
        assert_eq!(observed.0.generation, control.logical_generation());
        assert_eq!(observed.1, None);
        assert!(
            observed.0.root > reference.0.root,
            "each root mints a fresh id"
        );
    }
    eprintln!(
        "LP657 RECORD {label} candidate: key={key:?} control=session generation={} root={} parent={:?}",
        observed.0.generation, observed.0.root, observed.1
    );
    actual.finish(Outcome::Ok);
    let epoch = test_support::epoch();
    assert_eq!(epoch.faults.load(Ordering::Relaxed), 0);
    let rows: Vec<_> = epoch
        .rows()
        .into_iter()
        .filter(|(k, _)| *k == key)
        .collect();
    assert_eq!(rows.len(), 1);
    let c = rows[0].1;
    assert_eq!((c.calls, c.ok, c.err, c.open, c.abandoned), (2, 2, 0, 0, 0));
    eprintln!(
        "LP657 MATCH {label}: PASS key={key:?} calls=2 ok=2 err=0 abandoned=0 open=0 faults=0"
    );
}

pub(super) fn lp657_reset_root(session: &mut Session, label: &str) {
    session.eval_rum_profile_reset(&[]).unwrap();
    assert!(segments::owner(&session.request_interrupt_control.borrow()).is_none());
    lp657_match(session, label);
}

fn lp657_handler(session: &mut Session, head: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    match head.to_string().as_str() {
        "LpProbeRoot" => lp657_reset_root(session, "reset-root"),
        "LpProbeChild" => lp657_match(session, "host-root-child-control"),
        "LpProbeReenter" => {
            let mut nested = lp657_session();
            assert!(!Arc::ptr_eq(
                &session.request_interrupt_control.borrow(),
                &nested.request_interrupt_control.borrow()
            ));
            nested.eval_text("LpProbeRoot[]")?;
            lp657_reset_root(session, "reentrancy-restored-parent");
        }
        "LpProbePanic" => {
            session.eval_rum_profile_reset(&[])?;
            panic!("brief-657 deliberate host callback unwind");
        }
        "LpProbeUnwind" => {
            let mut nested = lp657_session();
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                nested.eval_text("LpProbePanic[]")
            }));
            assert!(panic.is_err());
            drop(nested);
            lp657_reset_root(session, "unwind-restored-parent");
        }
        "LpProbeGate" => {
            use crate::runtime::profiling::{
                runtime_path_timing_start, state::LEXICAL_PROFILE_ACTIVE,
            };
            {
                let _publication = crate::runtime::profiling::lease::publish()
                    .expect("STOP: lease holder must publish profiling flags");
                LEXICAL_PROFILE_ACTIVE.store(2, Ordering::Relaxed)
            };
            assert!(runtime_path_timing_start("function.apply.evaluate").is_none());
            lp657_reset_root(session, "on-off-on-root");
        }
        "LpProbeGeneration" => {
            let prior = segments::owner(&session.request_interrupt_control.borrow())
                .unwrap()
                .1;
            let accepted = session.accept_cancellable_request().unwrap();
            assert_ne!(
                prior.generation,
                session
                    .request_interrupt_control
                    .borrow()
                    .logical_generation()
            );
            lp657_match(session, "live-owner-inherits-generation");
            drop(accepted);
        }
        "LpProbeRollover" => {
            // Reach the same exhaustion branch as MAX_REQUEST_GENERATION requests.
            session.next_request_generation.set(0);
            let before = Arc::clone(&session.request_interrupt_control.borrow());
            let accepted = session.accept_cancellable_request().unwrap();
            assert!(!Arc::ptr_eq(
                &before,
                &session.request_interrupt_control.borrow()
            ));
            lp657_reset_root(session, "request-control-rollover");
            drop(accepted);
        }
        other => panic!("unknown probe {other}"),
    }
    Ok(Expr::small_integer(1))
}

pub(super) fn lp657_session() -> Session {
    let mut s = crate::runtime::test_builtins::session_with_test_control_builtins();
    for name in [
        "LpProbeRoot",
        "LpProbeChild",
        "LpProbeReenter",
        "LpProbePanic",
        "LpProbeUnwind",
        "LpProbeGate",
        "LpProbeGeneration",
        "LpProbeRollover",
    ] {
        s.register_vm_test_callback(BuiltinSpec::ordinary(
            name,
            "Disposable execution-context falsifier.",
            lp657_handler,
            MemoryGrowthContract::NonAmplifying,
        ));
    }
    s
}

pub(super) fn lp657_quiescent() {
    Session::logical_profile_test_assert_quiescent();
    assert_eq!(test_support::epoch().faults.load(Ordering::Relaxed), 0);
    eprintln!("LP657 QUIESCENT: PASS open=0 faults=0");
}

pub(super) fn lp658_assert_probe_record() {
    let key = AggregateKey::Runtime {
        phase: "function.apply.evaluate",
        source: None,
    };
    let rows = test_support::epoch().rows();
    let counts = rows.iter().find(|(actual, _)| *actual == key).unwrap().1;
    assert_eq!(
        (
            counts.calls,
            counts.ok,
            counts.err,
            counts.abandoned,
            counts.open
        ),
        (2, 2, 0, 0, 0)
    );
    lp657_quiescent();
}

// Brief 660: registered host callbacks combine the previously separate routes.
fn lp660_reset_suspend(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    s.eval_rum_profile_reset(&[])?;
    assert!(segments::owner(&s.request_interrupt_control.borrow()).is_none());
    eprintln!("LP660 SUSPEND: reset=true session_owner=None direct_input=true");
    s.eval_input_string(&[Expr::string("combined")])
}

fn lp660_observe(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    super::PHASE_LIFO.with_borrow(|stack| {
        let records: Vec<_> = stack.iter()
            .filter(|entry| entry.key == super::PhaseKey::CompoundItemEvaluate)
            .filter_map(|entry| entry.call.as_ref())
            .filter_map(|call| call.inner.epoch.inspect(call.inner.record).map(|record| (call, record)))
            .collect();
        assert_eq!(records.len(), 1, "exactly the resumed compound item must exist");
        let (call, (owner, parent, policy)) = &records[0];
        let key = call.inner.epoch.path(call.inner.record).unwrap().key;
        let own = Arc::ptr_eq(&owner.control, &s.request_interrupt_control.borrow());
        eprintln!("LP660 RESUMED RECORD key={key:?} owner=session:{own} generation={} root={} parent={parent:?} policy={policy:?}", owner.generation, owner.root);
        assert_eq!(key, AggregateKey::Runtime { phase: "compound.item.evaluate", source: None });
        assert!(own, "resumed free phase inherited another session's owner");
        assert_eq!(owner.generation, s.request_interrupt_control.borrow().logical_generation());
        assert_eq!(*parent, None, "no captured open segment at this resume");
        assert_eq!(*policy, Policy::Expr);
        assert!(owner.root > 0);
    });
    Ok(Expr::small_integer(1))
}

pub(super) fn lp660_session() -> Session {
    let mut s = lp657_session();
    for (name, handler) in [
        (
            "Lp660ResetSuspend",
            lp660_reset_suspend as fn(&mut Session, &Expr, &SharedArgs) -> Result<Expr, EvalError>,
        ),
        ("Lp660Observe", lp660_observe),
        ("Lp660DeferredNested", lp660_deferred_nested),
        ("Lp660NestedResume", lp660_nested_resume),
    ] {
        s.register_vm_test_callback(BuiltinSpec::ordinary(
            name,
            "Disposable combined context falsifier.",
            handler,
            MemoryGrowthContract::NonAmplifying,
        ));
    }
    s
}

fn lp660_deferred_nested(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    s.eval_rum_profile_reset(&[])?;
    let mut nested = lp660_session();
    assert!(!Arc::ptr_eq(
        &s.request_interrupt_control.borrow(),
        &nested.request_interrupt_control.borrow()
    ));
    assert_eq!(nested.eval_text("7").unwrap().value, Expr::small_integer(7));
    assert!(segments::owner(&s.request_interrupt_control.borrow()).is_none());
    lp657_match(s, "combined-a-deferred-reset-nested-free");
    Ok(Expr::small_integer(1))
}

fn lp660_nested_resume(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let mut nested = LP660_NESTED.with_borrow_mut(|cell| cell.take().unwrap());
    assert!(segments::owner(&s.request_interrupt_control.borrow()).is_some());
    assert!(segments::owner(&nested.request_interrupt_control.borrow()).is_none());
    assert_eq!(
        nested
            .resume_eval_request_with_input("reply")
            .unwrap()
            .value,
        Expr::small_integer(1)
    );
    drop(nested);
    lp657_reset_root(s, "combined-d-nested-resume-restored-outer");
    Ok(Expr::small_integer(1))
}

pub(super) fn lp660_resume_terminal(label: &str) {
    let key = AggregateKey::Runtime {
        phase: "compound.item.evaluate",
        source: None,
    };
    let rows = test_support::epoch().rows();
    let c = rows.iter().find(|(actual, _)| *actual == key).unwrap().1;
    assert_eq!((c.calls, c.ok, c.err, c.abandoned, c.open), (1, 1, 0, 0, 0));
    lp657_quiescent();
    eprintln!(
        "LP660 COMBINED {label}: PASS key=compound.item.evaluate source=None calls=1 ok=1 err=0 abandoned=0 open=0 faults=0"
    );
}
