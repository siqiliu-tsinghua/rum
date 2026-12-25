use super::{check::coverage, *};
use crate::runtime::{
    BuiltinFn, BuiltinSpec, EvalError, MemoryGrowthContract, expr_as_non_negative_usize,
    system_expr,
};
use rum_core::SharedArgs;

pub(super) fn fixture(handler: BuiltinFn) -> Session {
    let mut s = Session::new();
    s.register_builtin(BuiltinSpec::ordinary(
        "GrowthFixture",
        "test observation",
        handler,
        MemoryGrowthContract::Delegated,
    ));
    s
}

fn checkpoint(s: &mut Session) -> Result<usize, EvalError> {
    let _op = begin(s, Phase::Checkpoint);
    let sample = s.eval_memory_in_use(&system_expr("MemoryInUse"), &[])?;
    let used = expr_as_non_negative_usize(&sample).unwrap();
    assert_eq!(occurrence::session_breakdown(s).total(), Bytes::Exact(used));
    let limit = s.active_memory_limit().unwrap();
    let room = limit - used;
    s.enforce_active_memory_limit_for_projected_bytes(room)?;
    assert!(matches!(
        s.enforce_active_memory_limit_for_projected_bytes(room + 1),
        Err(EvalError::MemoryConstraintExceeded { limit: n }) if n == limit
    ));
    Ok(used)
}

#[test]
fn known_session_delta_moves_the_last_successful_projection() {
    let mut s = fixture(|s, _, _| {
        let _owner = owner(s, Place::Fixture);
        let before = checkpoint(s)?;
        let mut text = String::with_capacity(8192);
        text.push('x');
        let capacity = text.capacity();
        let slots = s.queued_input_responses.capacity();
        s.queue_input_response(text);
        let after = checkpoint(s)?;
        let extra = s.queued_input_responses.capacity() - slots;
        let expected = capacity + extra * size_of::<String>();
        assert_eq!(after - before, expected);
        Ok(Expr::small_integer(expected as i64))
    });
    let (out, log) = observe(&mut s, "MemoryConstrained[GrowthFixture[],4194304,blocked]");
    let expected = expr_as_non_negative_usize(&out.unwrap().value).unwrap();
    let mut readings = vec![];
    for e in &log.events {
        if let Action::Admit {
            session,
            retained,
            bytes,
            limit,
        } = e.action
        {
            assert_eq!(retained, 0);
            assert_eq!(session + bytes, limit);
            assert_eq!(
                log.events[e.at - 1].action,
                Action::Project {
                    bytes,
                    limit: Some(limit)
                }
            );
            assert_eq!(
                log.events[e.at + 1].action,
                Action::Project {
                    bytes: bytes + 1,
                    limit: Some(limit)
                }
            );
            assert_eq!(log.events[e.at + 2].action, Action::End);
            readings.push((session, bytes));
        }
    }
    assert_eq!(readings.len(), 2);
    assert_eq!(readings[1].0 - readings[0].0, expected);
    assert_eq!(readings[0].1 - readings[1].1, expected);
    println!("S +{expected} headroom -{expected} R=0 exact fits, +1 refuses");
}

fn lease(s: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    let bytes = expr_as_non_negative_usize(&args[0]).unwrap();
    let _owner = owner(s, Place::Retained);
    let result = s
        .accounting_context()
        .unwrap()
        .with_retention(|mut cx, mut values| {
            cx.reserve(&mut values, 16)?;
            for _ in 0..11 {
                cx.push(&mut values, Expr::string("x".repeat(bytes)))?;
            }
            cx.finish_list(values)
        });
    let retired = s.retention_snapshot().unwrap();
    assert_eq!(
        (retired.bytes, retired.live, retired.releases),
        (Some(0), 0, 1)
    );
    result
}

#[test]
fn known_lease_retains_slots_and_every_text_occurrence_until_transfer() {
    let slot = size_of::<Expr>();
    for bytes in [1, 16384] {
        let mut s = fixture(lease);
        let input = format!("MemoryConstrained[GrowthFixture[{bytes}],4194304,blocked]");
        let (out, log) = observe(&mut s, &input);
        let Expr::Call { args, .. } = out.unwrap().value else {
            panic!("expected lease output")
        };
        assert_eq!(args.as_slice(), vec![Expr::string("x".repeat(bytes)); 11]);
        let events = &log.events;
        assert_eq!(coverage(events, Place::Retained), Ok(()));
        let mut pushes = 0;
        let mut reserves = 0;
        let mut transfers = 0;
        let mut baseline = None;
        for e in events {
            match e.action {
                Action::Admit {
                    session,
                    retained,
                    bytes: 0,
                    ..
                } => {
                    assert_eq!(session, *baseline.get_or_insert(session));
                    let phase = e.key.phase.unwrap().0;
                    let count = pushes + usize::from(phase == Phase::Push);
                    let head = if phase == Phase::Publish {
                        2 * slot + "System`List".len()
                    } else {
                        0
                    };
                    assert_eq!(retained, 16 * slot + count * bytes + head);
                }
                Action::Changed(state) => {
                    if e.key.phase.unwrap().0 == Phase::Reserve {
                        reserves += 1;
                    } else {
                        pushes += 1;
                    }
                    assert_eq!(
                        state,
                        State {
                            len: pushes,
                            capacity: 16,
                            occupied: pushes * (slot + bytes)
                        }
                    );
                }
                Action::Transfer(state) => {
                    transfers += 1;
                    assert_eq!(state.bytes(), 16 * slot + 11 * bytes);
                }
                _ => (),
            }
        }
        assert_eq!((reserves, pushes, transfers), (12, 11, 1));
        println!(
            "R={} S unchanged, 16 slots, 11 occurrences, 1 transfer, retired=0",
            16 * slot + 11 * bytes
        );
    }
}

#[test]
fn one_byte_less_stops_before_the_seventh_push_and_retires_the_lease() {
    let run = |limit| {
        let body = format!("MemoryConstrained[GrowthFixture[16384],{limit},blocked]");
        let mut s = fixture(lease);
        let (out, log) = observe(&mut s, &body);
        let out = out.unwrap();
        assert!(out.messages.is_empty());
        (out.value, log.events)
    };
    let baseline = |events: &[Event]| {
        events
            .iter()
            .find_map(|event| match event.action {
                Action::Admit { session, .. } => Some(session),
                _ => None,
            })
            .unwrap()
    };
    let (_, ample) = run(4194304);
    let s = baseline(&ample);
    let exact = s + 16 * size_of::<Expr>() + 7 * 16384;
    let blocked = Session::new().lower_text("blocked").unwrap();
    for (limit, completed) in [(exact, 7), (exact - 1, 6)] {
        let (value, events) = run(limit);
        assert_eq!(value, blocked);
        assert_eq!(baseline(&events), s);
        let pushes: Vec<_> = events
            .iter()
            .filter(|event| {
                matches!(event.key.phase, Some((Phase::Push, _)))
                    && matches!(event.action, Action::Changed(_))
            })
            .collect();
        assert_eq!(pushes.len(), completed);
        // The rejected push never reaches its attempt, the previous prefix
        // remains owned until unwinding, and there is no transfer.
        let release = events
            .iter()
            .find(|e| e.action == Action::Release)
            .unwrap()
            .at;
        assert_eq!(events[release - 1].action, Action::End);
        let rejected = events[release - 2];
        assert!(matches!(rejected.key.phase, Some((Phase::Push, _))));
        assert_eq!(
            rejected.action,
            Action::Project {
                bytes: 0,
                limit: Some(limit)
            }
        );
        assert_eq!(events[release - 3].action, Action::Begin);
        assert_eq!(events[release - 3].key, rejected.key);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e.action, Action::Transfer(_)))
        );
        println!("S={s} limit={limit} completed={completed} refused before next push, retired=0");
    }
}
