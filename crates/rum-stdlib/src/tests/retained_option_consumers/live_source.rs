//! Observe the actual option fields and the active admission boundary on both
//! sides of the parse. Only these tests enable the thread-local recorder.
use super::{Route, Session, SessionRequestError};
use rum_runtime::EvalError;
use std::cell::RefCell;

#[derive(Debug, PartialEq, Eq)]
struct Charge {
    live: usize,
    retained: usize,
    admitted: usize,
}

#[derive(Default)]
struct Observation {
    charges: Vec<Charge>,
    copies: Vec<usize>,
}

thread_local! {
    static WATCH: RefCell<Option<Observation>> = const { RefCell::new(None) };
}

pub(crate) fn copied(source: Option<&str>, field: Option<&String>) {
    WATCH.with_borrow_mut(|slot| {
        if let Some(watch) = slot {
            assert_eq!(source.is_some(), field.is_some(), "option presence changed");
            let (Some(source), Some(field)) = (source, field) else {
                return;
            };
            assert_eq!(field.len(), source.len(), "copy exceeds its live source");
            assert_eq!(field, source, "copy changed the selected UTF-8 bytes");
            assert_eq!(
                field.capacity(),
                source.len(),
                "copy reserved excess capacity"
            );
            watch.copies.push(field.len());
        }
    });
}

// Find the first rejected projected byte. MemoryInUse excludes R, and simply
// sampling the ledger would miss an admission path that stopped adding R.
fn admission(session: &Session) -> usize {
    let limit = session.active_memory_limit().unwrap();
    let check = |extra| match session.enforce_active_memory_limit_for_projected_bytes(extra) {
        Ok(()) => true,
        Err(EvalError::MemoryConstraintExceeded { limit: actual }) if actual == limit => false,
        other => panic!("unexpected projected admission {other:?}"),
    };
    let (mut low, mut high) = (0, limit);
    assert!(check(low) && !check(high));
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if check(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    limit - low
}

pub(crate) fn checkpoint(session: &Session) {
    WATCH.with_borrow_mut(|slot| {
        if let Some(watch) = slot {
            let (live, retained) = session
                .retention_snapshot()
                .map_or((0, 0), |r| (r.live, r.bytes.unwrap()));
            watch.charges.push(Charge {
                live,
                retained,
                admitted: admission(session),
            });
        }
    });
}

fn observe(route: Route, name: &str, args: &str, expected: &[usize]) -> Charge {
    observe_in(route.session(name), route, name, args, expected, false)
}

fn observe_in(
    mut session: Session,
    route: Route,
    name: &str,
    args: &str,
    expected: &[usize],
    resume: bool,
) -> Charge {
    let call = format!("MemoryConstrained[{name}[{args}], 1000000000]");
    if resume {
        let stop = session.eval_request(&call).unwrap_err().error;
        let SessionRequestError::InputRequired { request } = stop else {
            panic!("expected a delayed option stop, got {stop:?}");
        };
        assert_eq!(request.prompt, "go");
    }
    assert!(WATCH.replace(Some(Observation::default())).is_none());
    let value = if resume {
        session.resume_eval_request_with_input("ok").unwrap().value
    } else {
        session.eval_text(&call).unwrap().value
    };
    let observation = WATCH.take().unwrap();
    assert_ne!(value, rum_core::Expr::system_symbol("$Failed"), "{call}");
    assert_eq!(observation.copies, expected, "{route:?} {call}");
    let [before, after]: [Charge; 2] = observation.charges.try_into().unwrap();
    assert_eq!(before, after, "live source charge changed during {name}");
    assert!(
        session
            .retention_snapshot()
            .is_none_or(|r| r.live == 0 && r.bytes == Some(0))
    );
    before
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Answer,
    Prefix,
    ResumedAnswer,
    ResumedPrefix,
    Immediate,
    Stored,
}

// Grow just one option RHS. A delayed answer varies neither the call's
// spelling length nor any other input payload. The prefix case forces a
// second guest call with the first answer still live in the merged rules.
fn check_growth(route: Route, name: &str, unit: &str, input: &str, key: &str) {
    use Source::*;
    for source in [
        Answer,
        Prefix,
        Immediate,
        Stored,
        ResumedAnswer,
        ResumedPrefix,
    ] {
        let measure = |n: usize| {
            let mut session = route.session(name);
            let value = format!(r#"StringRepeat["{unit}", {n}]"#);
            let delayed = format!(r#""{key}" :> {value}"#);
            let eager = format!(r#""{key}" -> {value}"#);
            let resume = matches!(source, ResumedAnswer | ResumedPrefix);
            let args = match source {
                Answer => format!("{input}, {delayed}"),
                ResumedAnswer => format!(r#"{input}, "{key}" :> (InputString["go"]; {value})"#),
                Prefix | ResumedPrefix => {
                    let (next, rhs) = if name == "AlignColumns" {
                        ("Separator", r#""x""#)
                    } else {
                        ("DecodeQuery", "True")
                    };
                    let pause = if resume { r#"InputString["go"]; "# } else { "" };
                    format!(r#"{input}, {delayed}, "{next}" :> ({pause}{rhs})"#)
                }
                Immediate => format!("{input}, {eager}"),
                Stored => {
                    // Re-protecting clears the call stability cache so only
                    // the stored option contributes variable bytes to S.
                    session
                        .eval_text(&format!(
                            "Unprotect[{name}]; SetOptions[{name}, {eager}]; Protect[{name}]; Null"
                        ))
                        .unwrap();
                    input.to_string()
                }
            };
            let mut expected = Vec::new();
            if name == "AlignColumns" && source != Stored {
                expected.push(2);
            }
            expected.push(n * unit.len());
            if name == "AlignColumns" && matches!(source, Prefix | ResumedPrefix) {
                expected.push(1);
            }
            observe_in(session, route, name, &args, &expected, resume)
        };
        let (short, long) = (measure(1024), measure(8192));
        let delta = (8192 - 1024) * unit.len();
        println!(
            "LIVE_SOURCE {name} {route:?} {source:?} delta={delta} short={short:?} long={long:?}"
        );
        // Native R includes the merged rule and, for a stored default,
        // its snapshot as well. S holds immediate arguments and defaults.
        // Native resume keeps a frozen receipt alongside the working one.
        // Only the earlier prefix was already present in the frozen S roots.
        // The VM holds one charged source in S on each path.
        let (live, retained, session) = match (route, source) {
            (Route::Rebound, Stored) => (1, 2 * delta, delta),
            (Route::Rebound, Immediate) => (1, delta, delta),
            (Route::Rebound, Answer | Prefix) => (1, delta, 0),
            (Route::Rebound, ResumedAnswer) => (2, delta, 0),
            (Route::Rebound, ResumedPrefix) => (2, delta, delta),
            (Route::Vm, _) => (0, 0, delta),
        };
        assert_eq!((short.live, long.live), (live, live));
        assert_eq!(
            long.retained.checked_sub(short.retained),
            Some(retained),
            "R lost the option source"
        );
        assert_eq!(
            long.admitted.checked_sub(short.admitted),
            Some(session + retained),
            "admission lost the option source"
        );
    }
}

#[test]
fn separator_copy_is_bounded_by_live_input() {
    for route in [Route::Rebound, Route::Vm] {
        check_growth(route, "AlignColumns", "界", r#"{{"a","b"}}"#, "Separator");
        observe(
            route,
            "AlignColumns",
            r#"{{"a","b"}}, "Separator" -> "", "Separator" -> "a界", "Separator" -> "😺""#,
            &[2, 0, 4, 4],
        );
    }
}

#[test]
fn scheme_copy_is_bounded_by_live_input() {
    for route in [Route::Rebound, Route::Vm] {
        check_growth(route, "UrlParse", "a", r#""example.test""#, "DefaultScheme");
        observe(
            route,
            "UrlParse",
            r#""example.test", "DefaultScheme" -> "first", "DefaultScheme" -> "x+1""#,
            &[3],
        );
        observe(
            route,
            "UrlParse",
            r#""https://example.test", "DefaultScheme" -> "first", "DefaultScheme" -> None"#,
            &[],
        );
    }
}
