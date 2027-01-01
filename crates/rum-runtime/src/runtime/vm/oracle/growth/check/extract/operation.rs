//! A projection covers one adjacent attempt and one observed outcome.
use super::*;

pub(super) fn operation(
    events: &[Event],
    begin: Event,
    end: usize,
    n: usize,
    live: &mut Live,
) -> Result<usize, Gap> {
    let phase = live.phase(n);
    assert_eq!(begin.key.phase, Some((phase, begin.at)));
    let body = &events[begin.at + 1..end];
    let child = match body.first().map(|e| e.action) {
        Some(Action::Plan(Step::Source(w))) => Some(w),
        _ => None,
    };
    assert_eq!(child.is_some(), phase == Phase::Select);
    let needed = live.needed(phase, n, child);
    let mut attempts = body.iter().filter(|e| {
        matches!(
            e.action,
            Action::Plan(Step::Attempt(..)) | Action::Attempt { .. }
        )
    });
    let Some(&attempt) = attempts.next() else {
        if body
            .iter()
            .filter(|e| matches!(e.action, Action::Project { .. }))
            .count()
            > 1
        {
            return Err(Gap::Duplicate);
        }
        for e in body {
            if e.key != begin.key {
                return Err(Gap::Foreign);
            }
            match e.action {
                Action::Project { bytes, .. } => exact(bytes, needed)?,
                Action::Plan(Step::Source(_) | Step::Unwind) | Action::Abandon(_) => (),
                _ => return Err(Gap::MissingAttempt),
            }
        }
        return Ok(0);
    };
    let offered = admitted(events, attempt, end)?;
    if attempts.next().is_some()
        || body
            .iter()
            .filter(|e| matches!(e.action, Action::Admit { .. }))
            .count()
            != 1
    {
        return Err(Gap::Duplicate);
    }
    if body
        .iter()
        .filter(|e| matches!(e.action, Action::Project { .. }))
        .count()
        != 1
    {
        return Err(Gap::Duplicate);
    }
    exact(offered, needed)?;
    assert!(body.iter().all(|e| e.key == begin.key), "foreign operation");
    assert_eq!(attempt.at, begin.at + 3 + usize::from(child.is_some()));
    let requested = match phase {
        Phase::Outer | Phase::Reserve => n,
        Phase::Inner | Phase::Select => 1,
        _ => 0,
    };
    match attempt.action {
        Action::Plan(Step::Attempt(storage, count)) => {
            assert!(matches!(phase, Phase::Outer | Phase::Inner));
            live.verify(storage);
            assert_eq!(count, requested);
        }
        Action::Attempt {
            before,
            additional,
            receipt,
        } => {
            assert_eq!(
                (before, additional, receipt),
                (live.prefix, requested, None)
            );
        }
        _ => return Err(Gap::MissingAttempt),
    }
    let outcomes: Vec<_> = events[attempt.at + 1..end]
        .iter()
        .map(|e| e.action)
        .filter(|a| !matches!(a, Action::Abandon(_)))
        .collect();
    match outcomes.as_slice() {
        [Action::Plan(Step::Failed)] => assert!(matches!(
            phase,
            Phase::Outer | Phase::Inner | Phase::Reserve
        )),
        [Action::Plan(Step::Acquired(buf)), rest @ ..] => {
            let stride = match phase {
                Phase::Outer => size_of::<Vec<()>>(),
                Phase::Inner => 40,
                Phase::Reserve => size_of::<Expr>(),
                _ => panic!("unexpected reserve"),
            };
            assert_eq!(buf.stride, stride);
            let discard = rest.first() == Some(&Action::Plan(Step::Discard(*buf)));
            let unwind = rest.last() == Some(&Action::Plan(Step::Unwind));
            if discard {
                assert_ne!(buf.capacity, requested);
            } else {
                exact(offered, live.plan() + buf.bytes())?;
            }
            if phase == Phase::Outer {
                live.outer = Some(*buf);
            }
            if discard || unwind {
                let mut disposition = vec![];
                if discard {
                    disposition.push(Action::Plan(Step::Discard(*buf)));
                }
                if phase == Phase::Inner {
                    disposition.push(Action::Plan(Step::Released(*buf)));
                }
                if unwind {
                    disposition.push(Action::Plan(Step::Unwind));
                }
                assert_eq!(rest, disposition, "one unlinked disposition");
                if phase == Phase::Reserve {
                    live.prefix.capacity = buf.capacity;
                }
            } else {
                match (phase, rest) {
                    (Phase::Outer, []) => (),
                    (Phase::Inner, [Action::Plan(Step::Linked(storage, linked))]) => {
                        assert_eq!(linked, buf);
                        live.inner.push(*linked);
                        live.verify(*storage);
                    }
                    (Phase::Reserve, [Action::Changed(state)]) => {
                        live.result = Some(*buf);
                        live.prefix.capacity = n;
                        assert_eq!(*state, live.prefix);
                    }
                    _ => return Err(Gap::Duplicate),
                }
            }
        }
        [Action::Changed(after)] | [Action::Changed(after), Action::Plan(Step::Unwind)]
            if phase == Phase::Select =>
        {
            assert_eq!((after.len, after.capacity), (live.prefix.len + 1, n));
            let added = after.occupied.checked_sub(live.prefix.occupied).unwrap();
            assert!((size_of::<Expr>()..=child.unwrap()).contains(&added));
            live.bound += child.unwrap();
            live.prefix = *after;
        }
        [
            Action::Transfer(state),
            Action::Plan(Step::Live(storage, result)),
        ] if phase == Phase::Publish => {
            assert_eq!(
                live.result,
                Some(*result),
                "result moved without reallocation"
            );
            assert_eq!(live.prefix, *state);
            live.verify(*storage);
        }
        _ => return Err(Gap::Duplicate),
    }
    Ok(1)
}
