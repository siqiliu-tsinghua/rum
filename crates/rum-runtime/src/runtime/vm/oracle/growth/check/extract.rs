//! Reconcile the plan, the pending singleton, the occupied prefix and the
//! eventual List allocation independently of the production measurements.
use super::*;
use plan::{Buffer, Step, Storage};

#[derive(Default)]
struct Live {
    outer: Option<Buffer>,
    inner: Vec<Buffer>,
    result: Option<Buffer>,
    prefix: State,
    bound: usize,
}

impl Live {
    fn plan(&self) -> usize {
        self.outer.map_or(0, Buffer::bytes) + self.inner.iter().map(|b| b.bytes()).sum::<usize>()
    }

    fn verify(&self, storage: Storage) {
        if let Some(outer) = self.outer {
            assert_eq!(storage.outer, outer);
        } else {
            assert_eq!(storage.outer.capacity, 0);
        }
        assert_eq!(storage.linked, self.inner.len());
        assert_eq!(storage.inner + storage.outer.bytes(), self.plan());
    }

    fn phase(&self, n: usize) -> Phase {
        if self.outer.is_none() && n != 0 {
            Phase::Outer
        } else if self.inner.len() != n {
            Phase::Inner
        } else if self.result.is_none() {
            Phase::Reserve
        } else if self.prefix.len < n {
            Phase::Select
        } else {
            Phase::Publish
        }
    }

    fn needed(&self, phase: Phase, n: usize, child: Option<usize>) -> usize {
        let slot = size_of::<Expr>();
        let spare = (self.prefix.capacity - self.prefix.len) * slot;
        assert!(self.prefix.occupied <= self.bound);
        self.plan()
            + match phase {
                Phase::Outer => n * size_of::<Vec<()>>(),
                Phase::Inner => 40,
                Phase::Reserve => n * slot,
                Phase::Select => self.bound + spare + 2 * child.unwrap(),
                Phase::Publish => {
                    self.bound + spare + slot + weight(&crate::runtime::system_expr("List"))
                }
                _ => panic!("unexpected Extract phase"),
            }
    }
}

fn exact(offered: usize, needed: usize) -> Result<(), Gap> {
    use std::cmp::Ordering::*;
    match offered.cmp(&needed) {
        Less => Err(Gap::Short { offered, needed }),
        Greater => Err(Gap::Excess { offered, needed }),
        Equal => Ok(()),
    }
}

mod operation;
use operation::operation;

pub(super) fn check(events: &[Event], open: Event, n: usize) -> Result<usize, Gap> {
    assert_eq!(open.key.name, Symbol::system("Extract"));
    let entry = events[open.key.call];
    assert_eq!(entry.at + 1, open.at, "work before opening Extract owner");
    assert_eq!(entry.action, Action::Enter);
    assert_eq!(
        entry.key,
        Key {
            owner: None,
            ..open.key
        }
    );
    assert!(entry.key.generation.is_some());
    assert_eq!(events[open.at + 1].key, open.key);
    assert!(
        !events
            .iter()
            .any(|e| e.key.call == open.key.call && e.action == Action::Plan(Step::Parse)),
        "ordinary parse during selected call"
    );
    let mut live = Live::default();
    let mut terminal = false;
    let mut dropped = false;
    let mut released = vec![];
    let mut attempts = 0;
    let mut ended = false;
    let mut refused = false;
    for &e in &events[open.at + 1..] {
        if !matches!(e.action, Action::Admit { .. }) {
            assert_eq!(e.key.owner, open.key.owner, "nested entry in selected call");
            assert_eq!(
                Key {
                    phase: None,
                    ..e.key
                },
                open.key
            );
        }
        match e.action {
            Action::Begin => {
                assert!(!terminal && !refused);
                let end = events[e.at + 1..]
                    .iter()
                    .find(|v| v.key == e.key && v.action == Action::End)
                    .unwrap();
                let count = operation(events, e, end.at, n, &mut live)?;
                refused = count == 0
                    || events[e.at + 1..end.at].iter().any(|v| {
                        matches!(
                            v.action,
                            Action::Plan(Step::Failed | Step::Discard(_) | Step::Unwind)
                        )
                    });
                attempts += count;
            }
            Action::Transfer(state) | Action::Abandon(state) => {
                assert_eq!(live.prefix, state);
                assert_eq!(
                    refused,
                    matches!(e.action, Action::Abandon(_)),
                    "unexpected disposition"
                );
                assert!(!terminal);
                terminal = true;
            }
            Action::Plan(Step::Unwind) => {
                assert!(!terminal);
                terminal = true;
            }
            Action::Plan(Step::Dropping(storage)) => {
                assert!(terminal && !dropped && e.key.phase.is_none());
                live.verify(storage);
                dropped = true;
            }
            Action::Plan(Step::Released(buffer)) if e.key.phase.is_none() => {
                assert!(dropped && !ended);
                released.push(buffer);
            }
            Action::Plan(Step::End) => {
                assert!(!ended && terminal && dropped);
                assert_eq!(
                    released,
                    live.inner
                        .iter()
                        .copied()
                        .chain(live.outer)
                        .collect::<Vec<_>>()
                );
                ended = true;
            }
            Action::Release => {
                assert!(ended);
                let next = events[e.at + 1];
                assert_eq!(next.action, Action::Return, "unexpected work after handoff");
                assert_eq!(
                    next.key,
                    Key {
                        owner: None,
                        ..open.key
                    }
                );
                assert!(
                    !events[e.at + 1..]
                        .iter()
                        .any(|event| event.key.owner == open.key.owner)
                );
                return Ok(attempts);
            }
            _ => (),
        }
    }
    panic!("missing plan release")
}
