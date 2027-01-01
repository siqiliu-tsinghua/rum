//! Offline diagnostic, deliberately stricter than a return-value check. Only
//! isolated single-receipt scopes can use R here. Other owners, including
//! their previous steps, contribute no credit.
use super::*;

mod extract;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Gap {
    MissingAttempt,
    Skipped,
    Late,
    Foreign,
    Stale,
    NoSuccess,
    Duplicate,
    Excess { offered: usize, needed: usize },
    Short { offered: usize, needed: usize },
}

fn admitted(events: &[Event], attempt: Event, end: usize) -> Result<usize, Gap> {
    let key = attempt.key;
    let (_, start) = key.phase.unwrap();
    assert_eq!(events[start].action, Action::Begin);
    assert_eq!(events[start].key, key);
    let before = &events[start + 1..attempt.at];
    let success = |event: &Event| matches!(event.action, Action::Admit { .. });
    let prior = before.iter().rfind(|e| e.key == key && success(e));
    let Some(event) = prior else {
        // A real reserve also reconciles capacity afterwards. That later
        // success cannot explain away a foreign or refused pre-check.
        if before.iter().any(success) {
            return Err(Gap::Foreign);
        }
        if before
            .iter()
            .any(|e| e.key == key && matches!(e.action, Action::Project { .. }))
        {
            return Err(Gap::NoSuccess);
        }
        if events[attempt.at + 1..end]
            .iter()
            .any(|e| e.key == key && success(e))
        {
            return Err(Gap::Late);
        }
        return Err(Gap::Skipped);
    };
    // A grant is good for one adjacent attempt. A caller cannot bank it
    // across a second check, a mutation or a reentrant child.
    if event.at + 1 != attempt.at {
        return Err(Gap::Stale);
    }
    let Action::Admit {
        session,
        retained,
        bytes,
        limit,
    } = event.action
    else {
        return Err(Gap::NoSuccess);
    };
    let requested = events[event.at - 1];
    assert_eq!(requested.key, key);
    assert_eq!(
        requested.action,
        Action::Project {
            bytes,
            limit: Some(limit)
        }
    );
    assert!(
        session
            .checked_add(retained)
            .and_then(|n| n.checked_add(bytes))
            .is_some_and(|n| n <= limit)
    );
    if matches!(key.owner, Some((Place::Retained, _))) {
        // The attempt carries the *individual* live receipt, read from the
        // real accumulator immediately before the operation. Never add the
        // entire ledger to local projections.
        let Action::Attempt { receipt, .. } = attempt.action else {
            return Err(Gap::MissingAttempt);
        };
        assert_eq!(receipt, Some(retained));
        assert_eq!(bytes, 0);
        Ok(retained)
    } else {
        Ok(bytes)
    }
}

fn operation(events: &[Event], attempt: Event, prior: State) -> Result<State, Gap> {
    let key = attempt.key;
    let end = events[attempt.at + 1..]
        .iter()
        .find(|e| e.key == key && e.action == Action::End)
        .unwrap()
        .at;
    let offered = admitted(events, attempt, end)?;
    let Action::Attempt {
        before, additional, ..
    } = attempt.action
    else {
        return Err(Gap::MissingAttempt);
    };
    assert_eq!(before, prior, "previous live prefix");
    let mut results = events[attempt.at + 1..end]
        .iter()
        .filter(|e| e.key == key)
        .filter_map(|e| match e.action {
            Action::Changed(state) | Action::Transfer(state) => Some((state, false)),
            Action::Abandon(state) => Some((state, true)),
            _ => None,
        });
    let phase = key.phase.unwrap().0;
    let (after, abandoned) = results.next().expect("missing mutation or abandonment");
    assert_eq!(results.next(), None, "multiple changes on one admission");
    if abandoned {
        assert_eq!(phase, Phase::Select);
        assert_eq!(after, before, "invalid selector changed the prefix");
    } else {
        let requested = before.len.checked_add(additional).unwrap();
        assert!(after.capacity >= requested, "requested slots missing");
        let expected_len = match phase {
            Phase::Reserve | Phase::Publish => before.len,
            _ => requested,
        };
        assert_eq!(after.len, expected_len);
    }
    // Check the entire post-state, including spare and repeated children.
    // Publish additionally owns the inline call and its List head.
    let mut needed = after.bytes();
    if phase == Phase::Publish {
        needed = needed
            .checked_add(size_of::<Expr>() + weight(&crate::runtime::system_expr("List")))
            .unwrap();
    }
    if offered < needed {
        return Err(Gap::Short { offered, needed });
    }
    Ok(after)
}

pub(super) fn coverage(events: &[Event], place: Place) -> Result<(), Gap> {
    for (i, event) in events.iter().enumerate() {
        assert_eq!(event.at, i, "event order");
    }
    let mut attempts = 0;
    for open in events
        .iter()
        .filter(|e| e.action == Action::Open && e.key.owner == Some((place, e.at)))
    {
        if let Action::Plan(plan::Step::Start(n)) = events[open.at + 1].action {
            attempts += extract::check(events, *open, n)?;
            continue;
        }
        let mut state = State::default();
        let mut released = false;
        let mut terminal = false;
        let mut grew = false;
        for &e in events
            .iter()
            .skip(open.at + 1)
            .filter(|e| e.key.owner == open.key.owner)
        {
            assert_eq!(
                Key {
                    phase: None,
                    ..e.key
                },
                open.key,
                "owner changed invocation"
            );
            assert!(!released, "use after release");
            match e.action {
                Action::Attempt { .. } => {
                    assert!(!terminal, "use after transfer or abandonment");
                    state = operation(events, e, state)?;
                    grew = true;
                    attempts += 1;
                }
                Action::Changed(actual) => assert_eq!(actual, state, "unobserved change"),
                Action::Transfer(actual) | Action::Abandon(actual) => {
                    assert!(!terminal, "duplicate disposition");
                    assert_eq!(actual, state, "disposition changed prefix");
                    terminal = true;
                }
                Action::Release => released = true,
                _ => (),
            }
        }
        assert!(released, "missing owner release");
        assert!(!grew || terminal, "missing transfer or abandonment");
    }
    if attempts == 0 {
        Err(Gap::MissingAttempt)
    } else {
        Ok(())
    }
}
