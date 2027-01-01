//! End-to-end boundaries. A prior higher peak may prevent reaching a
//! particular offer. The selector tests also exercise those offers locally.
use super::{super::calibration::fixture, *};

fn grants(log: &record::Recording, limit: usize, retained: usize) -> (Option<usize>, Vec<usize>) {
    let mut base = None;
    let mut offers = vec![];
    for e in &log.events {
        if let Action::Admit {
            session,
            retained: r,
            bytes,
            limit: l,
        } = e.action
        {
            if e.key.name == Symbol::system("Extract") {
                assert_eq!(
                    (session, r, l),
                    (*base.get_or_insert(session), retained, limit)
                );
                offers.push(bytes);
            }
        }
    }
    (base, offers)
}

fn packed() -> String {
    let text = "x".repeat(4096);
    format!(r#"Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}]"#)
}

fn sweep(body: &str, expected: &[usize]) {
    let input = |limit: usize| format!("MemoryConstrained[{body},{limit:07},blocked]");
    let mut s = Session::new();
    let blocked = s.lower_text("blocked").unwrap();
    let (out, log) = observe(&mut s, &input(HIGH));
    let full = out.unwrap();
    assert!(full.messages.is_empty());
    let (session, offers) = grants(&log, HIGH, 0);
    let session = session.unwrap();
    assert_eq!(offers, expected);
    let peak = *expected.iter().max().unwrap();
    for &x in expected {
        for delta in [-1, 0, 1] {
            let limit = (session + x).checked_add_signed(delta).unwrap();
            let mut s = Session::new();
            let (out, log) = observe(&mut s, &input(limit));
            let out = out.unwrap();
            let (base, done) = grants(&log, limit, 0);
            let refused = expected.iter().position(|n| session + n > limit);
            let end = refused.unwrap_or(expected.len());
            let projected: Vec<_> = log
                .events
                .iter()
                .filter_map(|e| match e.action {
                    Action::Project {
                        bytes,
                        limit: Some(l),
                    } => {
                        assert_eq!(l, limit);
                        Some(bytes)
                    }
                    _ => None,
                })
                .collect();
            let count =
                |test: fn(Action) -> bool| log.events.iter().filter(|e| test(e.action)).count();
            println!(
                "boundary S={session} X={x} delta={delta} limit={limit} grants={} projects={} transfer={} blocked={}",
                done.len(),
                projected.len(),
                count(|a| matches!(a, Action::Transfer(_))),
                out.value == blocked
            );
            if limit < session {
                // The VM checks S before Build. There is no local offer yet.
                assert_eq!((x, delta), (0, -1));
                assert!(done.is_empty() && projected.is_empty());
                assert!(
                    !log.events
                        .iter()
                        .any(|e| e.key.name == Symbol::system("Extract"))
                );
                assert_eq!(out.value, blocked);
                assert_eq!(s.active_memory_limit(), None);
                continue;
            }
            assert_eq!(done, expected[..end]);
            assert_eq!(projected, expected[..end + usize::from(refused.is_some())]);
            assert_eq!(base, (end != 0).then_some(session));
            let check = if end == 0 {
                Err(Gap::MissingAttempt)
            } else {
                Ok(())
            };
            assert_eq!(coverage(&log.events, Place::Extract), check);
            assert_eq!(
                count(|a| matches!(a, Action::Plan(Step::Attempt(..)) | Action::Attempt { .. })),
                end
            );
            assert_eq!(
                count(|a| matches!(a, Action::Abandon(_))),
                usize::from(refused.is_some())
            );
            assert_eq!(
                count(|a| matches!(a, Action::Transfer(_))),
                usize::from(refused.is_none())
            );
            assert!(out.messages.is_empty());
            if refused.is_some() {
                assert_eq!(out.value, blocked);
            } else {
                assert_eq!(out, full);
            }
            assert_eq!(s.active_memory_limit(), None);
            assert_eq!(s.retention_snapshot(), None);
            assert!(log.waiting.is_none());
            if x == peak && delta == -1 {
                let mut old = legacy_extract();
                let legacy = old.eval_request(&input(limit)).unwrap();
                println!(
                    "peak limit={limit} reattested blocked={} untouched blocked={}",
                    legacy.value == blocked,
                    out.value == blocked
                );
                assert_eq!(legacy, full);
            }
        }
    }
}

#[test]
fn every_packed_offer_and_both_neighbors() {
    let offers = [72, 112, 152, 192, 288, 8544, 12640, 16736, 12651];
    assert_eq!(
        offers[4..].iter().map(|x| x - 192).collect::<Vec<_>>(),
        [96, 8352, 12448, 16544, 12459]
    );
    sweep(&packed(), &offers);
}

#[test]
fn publication_is_the_peak_for_one_small_integer() {
    sweep("Extract[{42},{{1}}]", &[24, 64, 96, 160, 171]);
}

#[test]
fn empty_has_no_plan_allocation() {
    sweep("Extract[{42},{}]", &[0, 75]);
}

fn enclosing() -> Session {
    fixture(|s, _, _| {
        let expr = s.lower_text(&packed())?;
        let result = s
            .accounting_context()
            .unwrap()
            .with_retention(|mut cx, mut values| {
                cx.reserve(&mut values, 16)?;
                cx.push(&mut values, Expr::string("r".repeat(8192)))?;
                match cx.evaluate(values, expr).and_then(|value| value.adopt()) {
                    Ok((cx, values)) => cx.finish_list(values),
                    Err(failure) => Ok(failure.finish()),
                }
            });
        let retired = s.retention_snapshot().unwrap();
        assert_eq!((retired.live, retired.bytes), (0, Some(0)));
        result
    })
}

#[test]
fn nested_leased_prefix_contributes_once_through_handoff_or_refusal() {
    let input = |limit: usize| format!("MemoryConstrained[GrowthFixture[],{limit:07},blocked]");
    let retained = 16 * 32 + 8192;
    let (out, log) = observe(&mut enclosing(), &input(HIGH));
    let expected = out.unwrap();
    let (base, offers) = grants(&log, HIGH, retained);
    let base = base.unwrap();
    assert_eq!(offers, [72, 112, 152, 192, 288, 8544, 12640, 16736, 12651]);
    for delta in [-1, 0, 1] {
        let limit = (base + retained + 16736).checked_add_signed(delta).unwrap();
        let mut s = enclosing();
        let (out, log) = observe(&mut s, &input(limit));
        let out = out.unwrap();
        let (session, local) = grants(&log, limit, retained);
        println!(
            "enclosing S={base} R={retained} limit={limit} X={local:?} blocked={}",
            out.value == s.lower_text("blocked").unwrap()
        );
        assert_eq!(session, Some(base));
        assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
        assert!(out.messages.is_empty());
        if delta < 0 {
            assert_eq!(local, offers[..7]);
            assert_eq!(out.value, s.lower_text("blocked").unwrap());
        } else {
            assert_eq!(local, offers);
            assert_eq!(out, expected);
        }
        assert_eq!(s.active_memory_limit(), None);
    }
}

#[test]
fn inner_and_outer_limits_choose_the_minimum_and_restore_after_refusal() {
    let input = |inner: usize, outer: usize| {
        format!(
            "MemoryConstrained[MemoryConstrained[{},{inner:07},inside],{outer:07},outside]",
            packed()
        )
    };
    let (out, log) = observe(&mut Session::new(), &input(HIGH, HIGH));
    let full = out.unwrap();
    let (base, offers) = grants(&log, HIGH, 0);
    let limit = base.unwrap() + 16736;
    for low_inside in [true, false] {
        for cap in [limit - 1, limit, limit + 1] {
            let mut s = Session::new();
            let request = if low_inside {
                input(cap, HIGH)
            } else {
                input(HIGH, cap)
            };
            let (out, log) = observe(&mut s, &request);
            let out = out.unwrap();
            let (session, local) = grants(&log, cap, 0);
            assert_eq!(session, base);
            assert!(out.messages.is_empty());
            if cap < limit {
                assert_eq!(local, offers[..7]);
                assert_eq!(out.value, s.lower_text("inside").unwrap());
            } else {
                assert_eq!(local, offers);
                assert_eq!(out, full);
            }
            assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
            assert!(s.active_memory_limit().is_none());
            assert!(s.retention_snapshot().is_none());
        }
    }
}
