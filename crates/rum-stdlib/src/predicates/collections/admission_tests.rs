//! Discriminate the shipped cursor from the saved native handler. A later
//! instruction boundary can refuse *after* allocation on either route.
use super::*;
use rum_runtime::kernel_api::{BuiltinSpec, MemoryGrowthContract as Growth};
use rum_runtime::{EvalTerminationReason, SessionRequestError};

type Event = (&'static str, usize, usize, usize, usize);
const SAVED: &str = "SavedExactly";
const VM: &str = "ContainsExactly";
const AMPLE: usize = 1_000_000_000;

fn stop(s: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    assert_eq!(
        args.as_ref(),
        &[Expr::small_integer(1), Expr::small_integer(1)]
    );
    s.test_note_relation("first pair", s.test_relation_working_bytes(), 1);
    Err(EvalError::VmError("first pair".into()))
}

fn installed(limit: Option<usize>) -> Session {
    let mut s = Session::new();
    crate::install_core(&mut s);
    assert!(matches!(
        s.option_reentry_registration::<OptionConsumer>(),
        (true, Some(_))
    ));
    for (name, saved) in [(VM, SAVED), ("DuplicateFreeQ", "SavedUnique")] {
        let spec = *s
            .registered_builtin_specs()
            .find(|b| b.name == name)
            .unwrap();
        s.register_builtin(BuiltinSpec::ordinary(
            saved,
            "invoke the saved native handler",
            spec.handler.unwrap(),
            spec.memory_growth,
        ));
    }
    s.register_builtin(BuiltinSpec::ordinary(
        "StopPair",
        "stop at first pair",
        stop,
        Growth::NonAmplifying,
    ));
    let mut limits = s.resource_limits();
    limits.eval_memory_limit = limit;
    s.set_resource_limits(limits);
    s.test_take_relation_events();
    s
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.0).collect()
}

fn matrix(events: &[Event], route: &str) -> Event {
    let site = if route == VM {
        "vm matrix"
    } else {
        "native matrix"
    };
    *events
        .iter()
        .find(|e| e.0 == site)
        .unwrap_or_else(|| panic!("{route} missed {site}: {events:?}"))
}

fn run(
    route: &str,
    m: usize,
    n: usize,
    limit: usize,
) -> (
    Vec<Event>,
    Result<Option<EvalTerminationReason>, SessionRequestError>,
) {
    let mut s = installed(Some(limit));
    let source = format!("{route}[Range[{m}],Range[{n}],SameTest->StopPair]");
    let error = s
        .eval_request(&source)
        .map(|v| v.termination)
        .map_err(|e| e.error);
    let events = s.test_take_relation_events();
    assert_eq!(s.test_relation_working_bytes(), 0);
    eprintln!("{route} {m}x{n} limit={limit} {events:?} {error:?}");
    assert!(s.pending_input_request().is_none());
    (events, error)
}

#[test]
fn entry_and_matrix_dimensions_are_observable() {
    for route in [SAVED, VM] {
        for (m, n) in [(0, 0), (0, 4096), (4096, 0), (2, 7), (8, 7), (8, 11)] {
            let (events, error) = run(route, m, n, AMPLE);
            let event = matrix(&events, route);
            assert_eq!((event.1, event.2), (m, n));
            let sites = names(&events);
            assert_eq!(
                sites[0],
                if route == VM {
                    "vm handler"
                } else {
                    "native handler"
                }
            );
            assert_eq!(sites.contains(&"native reentry"), route == SAVED);
            let actual = events.iter().find(|e| e.0 == "allocated").unwrap();
            assert_eq!((actual.1, actual.2), (m, m * n));
            assert_eq!(sites.contains(&"first pair"), m * n != 0);
            let copied: Vec<_> = events
                .iter()
                .filter(|e| e.0 == "side copied")
                .map(|e| (e.1, e.2))
                .collect();
            if route == VM {
                assert_eq!(copied, [(m, m), (n, n)]);
            } else {
                assert!(copied.is_empty());
                if m * n != 0 {
                    let first = events.iter().find(|e| e.0 == "first pair").unwrap();
                    assert_eq!(first.1, m * (size_of::<Vec<bool>>() + n));
                }
            }
            assert_eq!(error.is_err(), m * n != 0);
            if m * n == 0 {
                assert!(matches!(error, Ok(None)));
            }
        }
    }
}

fn square_boundary(route: &str) {
    const N: usize = 1024;
    let (events, _) = run(route, N, N, AMPLE);
    let (_, _, _, s, r) = matrix(&events, route);
    // Independent of both the production projector and the cursor visitor.
    // Range elements are small integers. StopPair is a System symbol.
    let matrix_bytes = N * (size_of::<Vec<bool>>() + N * size_of::<bool>());
    let extra = if route == VM {
        size_of::<SameTestMatrixState>()
            + (4 * N + 1) * size_of::<Expr>()
            + SYSTEM_CONTEXT.len()
            + "StopPair".len()
    } else {
        0
    };
    let need = matrix_bytes + extra;
    let exact = s + r + need;
    let (short, error) = run(route, N, N, exact - 1);
    let (fits, _) = run(route, N, N, exact);
    assert_eq!(matrix(&short, route), matrix(&events, route));
    assert_eq!(matrix(&fits, route), matrix(&events, route));
    assert!(!names(&short).contains(&"side reserve"));
    assert!(
        !names(&short).contains(&"allocate"),
        "reserve attempted on refusal: {short:?}"
    );
    assert!(matches!(
        error,
        Ok(Some(EvalTerminationReason::MemoryLimit))
    ));
    assert!(
        short
            .iter()
            .any(|e| e.0 == "refusal" && e.1 == need && e.2 == exact - 1)
    );
    let sites = names(&fits);
    let reserve = sites.iter().position(|&n| n == "allocate").unwrap();
    let grant = fits[reserve - 1];
    assert_eq!((grant.0, grant.1, grant.2), ("grant", need, exact));
    assert_eq!(sites[reserve + 1], "allocated");
    if route == VM {
        assert_eq!(
            &sites[reserve + 2..reserve + 6],
            ["side reserve", "side copied", "side reserve", "side copied"]
        );
    }
}

#[test]
fn saved_matrix_requires_admission_at_reserve() {
    square_boundary(SAVED)
}

#[test]
fn vm_matrix_requires_admission_at_reserve() {
    square_boundary(VM)
}

#[test]
fn option_wait_precedes_matrix_and_pair_wait_follows_it() {
    for route in [SAVED, VM] {
        for limit in [None, Some(AMPLE)] {
            for cancel_at in [None, Some("option"), Some("pair")] {
                let mut s = installed(limit);
                let cancel = s.request_cancel_handle();
                let source = format!(
                    r#"{route}[{{1,2}},{{3,4}},{{SameTest->Automatic,"SameTest":>(InputString["option"];Function[{{i,j}},InputString["pair"];True])}}]"#
                );
                let failure = s.eval_request(&source).unwrap_err();
                assert!(
                    matches!(&failure.error, SessionRequestError::InputRequired { request } if request.prompt=="option"),
                    "{:?}",
                    failure.error
                );
                let entry = s.test_take_relation_events();
                assert_eq!(
                    names(&entry),
                    [if route == VM {
                        "vm handler"
                    } else {
                        "native handler"
                    }]
                );
                if cancel_at != Some("option") {
                    for index in 0..4 {
                        let failure = s.resume_eval_request_with_input("go").unwrap_err();
                        assert!(
                            matches!(&failure.error, SessionRequestError::InputRequired { request } if request.prompt=="pair"),
                            "{:?}",
                            failure.error
                        );
                        let events = s.test_take_relation_events();
                        assert_eq!(names(&events).contains(&"allocate"), index == 0);
                        if index == 0 {
                            matrix(&events, route);
                            assert_eq!(names(&events).contains(&"native reentry"), route == SAVED);
                        }
                        if cancel_at.is_some() {
                            break;
                        }
                    }
                }
                if let Some(stage) = cancel_at {
                    cancel.cancel();
                    if stage == "option" {
                        s.retire_unserviceable_input_request().unwrap();
                    } else {
                        s.finish_cancelled_pending_evaluation_request().unwrap();
                    }
                } else {
                    assert_eq!(
                        s.resume_eval_request_with_input("go").unwrap().value,
                        system_expr("True")
                    );
                }
                assert!(s.pending_input_request().is_none());
                assert_eq!(s.test_relation_working_bytes(), 0);
                if let Some(snapshot) = s.retention_snapshot() {
                    assert_eq!((snapshot.live, snapshot.bytes), (0, Some(0)));
                }
                assert_eq!(s.eval_request("42").unwrap().value, Expr::small_integer(42));
            }
        }
    }
}

mod backing;
mod parked;

#[test]
fn a_linear_budget_never_reaches_reserve_or_callback() {
    let runs = [VM, SAVED].map(|route| (route, run(route, 1024, 1024, 524_288)));
    for (route, (events, failure)) in runs {
        matrix(&events, route);
        assert!(!names(&events).contains(&"side reserve"));
        assert!(!names(&events).contains(&"allocate"));
        assert!(!names(&events).contains(&"first pair"));
        assert!(matches!(
            failure,
            Ok(Some(EvalTerminationReason::MemoryLimit))
        ));
    }
}

mod controls;
mod routes;
