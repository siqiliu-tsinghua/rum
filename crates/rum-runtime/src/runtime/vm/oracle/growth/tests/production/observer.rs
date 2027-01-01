//! Calibrate against a recorded stock invocation, then change one fact
//! without moving the ordinal, underlying allocations or the guest result.
use super::*;

fn original() -> Vec<Event> {
    let (out, log) = observe(&mut Session::new(), REQUEST);
    assert!(out.unwrap().messages.is_empty());
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
    log.events
}

fn attempts(events: &[Event]) -> impl Iterator<Item = usize> + '_ {
    events
        .iter()
        .filter(|e| {
            matches!(
                e.action,
                Action::Plan(Step::Attempt(..)) | Action::Attempt { .. }
            )
        })
        .map(|e| e.at)
}

fn reject(events: &[Event], expected: Gap) {
    assert_eq!(coverage(events, Place::Extract), Err(expected));
}

#[test]
fn no_projection_can_be_omitted_reused_or_moved_after_an_attempt() {
    let original = original();
    assert_eq!(attempts(&original).count(), 9);
    for at in attempts(&original) {
        let mut copy = original.clone();
        let neutral = Action::Plan(Step::Failed);
        copy[at - 1].action = neutral;
        reject(&copy, Gap::NoSuccess);
        copy[at - 2].action = neutral;
        reject(&copy, Gap::Skipped);
        let mut copy = original.clone();
        copy[at - 2].action = original[at].action;
        copy[at - 1].action = original[at - 2].action;
        copy[at].action = original[at - 1].action;
        reject(&copy, Gap::Late);
        let mut copy = original.clone();
        copy[at].action = neutral;
        copy[at + 1].action = original[at].action;
        reject(&copy, Gap::Stale);
        let mut copy = original.clone();
        copy[at + 1].action = original[at].action;
        reject(&copy, Gap::Duplicate);
        copy[at + 1].action = original[at - 1].action;
        reject(&copy, Gap::Duplicate);
    }
}

#[test]
fn all_invocation_fields_and_the_phase_ordinal_bind_each_offer() {
    let original = original();
    let mut equal = None;
    for at in attempts(&original) {
        let key = original[at].key;
        for foreign in [
            Key {
                request: key.request + 1,
                ..key
            },
            Key {
                segment: key.segment + 1,
                ..key
            },
            Key {
                call: key.call + 1,
                ..key
            },
            Key {
                parent: Some(usize::MAX),
                ..key
            },
            Key {
                name: Symbol::system("Part"),
                ..key
            },
            Key {
                generation: None,
                ..key
            },
            Key {
                owner: Some((Place::Extract, at)),
                ..key
            },
            Key {
                phase: Some((key.phase.unwrap().0, at)),
                ..key
            },
        ] {
            let mut copy = original.clone();
            copy[at - 1].key = foreign;
            reject(&copy, Gap::Foreign);
        }
        if matches!(key.phase, Some((Phase::Select, _))) {
            let offer = original[at - 1];
            if let Some(previous) = equal {
                let mut copy = original.clone();
                let previous: Event = previous;
                assert_eq!(previous.action, offer.action);
                assert_ne!(previous.key.phase, key.phase);
                copy[at - 1].key = previous.key;
                reject(&copy, Gap::Foreign);
            }
            equal = Some(offer);
        }
    }
}

#[test]
fn short_excess_and_actual_allocations_are_independent_checks() {
    let original = original();
    for at in attempts(&original) {
        let Action::Admit { bytes: needed, .. } = original[at - 1].action else {
            panic!("no offer")
        };
        for offered in [needed - 1, needed + 1] {
            let mut copy = original.clone();
            for event in &mut copy[at - 2..at] {
                match &mut event.action {
                    Action::Admit { bytes, .. } | Action::Project { bytes, .. } => *bytes = offered,
                    _ => panic!("not adjacent"),
                }
            }
            let gap = if offered < needed {
                Gap::Short { offered, needed }
            } else {
                Gap::Excess { offered, needed }
            };
            reject(&copy, gap);
        }
        let mut copy = original.clone();
        if let Action::Plan(Step::Acquired(ref mut buf)) = copy[at + 1].action {
            buf.capacity += 1;
            let more = buf.stride;
            reject(
                &copy,
                Gap::Short {
                    offered: needed,
                    needed: needed + more,
                },
            );
        }
    }
}
