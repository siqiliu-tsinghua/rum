//! A Sow can return its input and append it to several active Reaps.
//! Observe only the lengths that change on the synchronous append turn.
//! No tag or value comparison is needed, even in the presence of a
//! suspended pattern test or several equal sown values.
use super::*;

struct Groups {
    depth: usize,
    scope: usize,
    lengths: Vec<Vec<usize>>,
}

pub(in crate::runtime::vm::machine) struct Harvest(Vec<Groups>);

impl Machine {
    pub(in crate::runtime::vm::machine) fn before_sow(
        &mut self,
        s: &Session,
        depth: usize,
    ) -> Option<Harvest> {
        if !marks(&mut self.state)?
            .iter()
            .any(|m| matches!(m.place, Place::Sown(d, _) if d == depth))
        {
            return None;
        }
        let reaps = self
            .frames
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, frame)| match frame {
                Frame::Scope(scope)
                    if matches!(scope.phase, crate::runtime::vm::scope::Phase::Reap) =>
                {
                    Some(i + 1)
                }
                _ => None,
            });
        Some(Harvest(
            reaps
                .zip(s.reap_scopes.iter().enumerate().rev())
                .map(|(depth, (scope, reap))| {
                    let lengths = reap
                        .buckets_by_pattern
                        .iter()
                        .map(|g| g.buckets.iter().map(|b| b.values.len()).collect())
                        .collect();
                    Groups {
                        depth,
                        scope,
                        lengths,
                    }
                })
                .collect(),
        ))
    }
}

impl Harvest {
    pub(in crate::runtime::vm::machine) fn finish(
        self,
        state: &mut Option<Box<State>>,
        s: &Session,
        depth: usize,
        slot: usize,
    ) {
        let Some(records) = marks(state) else { return };
        let n = records.len();
        for prior in self.0 {
            let Some(reap) = s.reap_scopes.get(prior.scope) else {
                continue;
            };
            for (group, (now, lengths)) in reap
                .buckets_by_pattern
                .iter()
                .zip(prior.lengths)
                .enumerate()
            {
                for (bucket, items) in now.buckets.iter().enumerate() {
                    let at = lengths.get(bucket).copied().unwrap_or(0);
                    if at == items.values.len() {
                        continue;
                    }
                    for i in 0..n {
                        let Place::Sown(d, arg) = records[i].place else {
                            continue;
                        };
                        if d != depth
                            || arg == 1 && (reap.handler.is_none() || bucket < lengths.len())
                        {
                            continue;
                        }
                        let mut copy = records[i].clone();
                        copy.place = Place::Harvest(prior.depth);
                        if arg == 0 {
                            copy.path.push(at);
                        }
                        if reap.handler.is_some() {
                            copy.path.push(usize::from(arg == 0));
                        }
                        copy.path.push(bucket);
                        if reap.pattern_list_form {
                            copy.path.push(group);
                        }
                        records.push(copy);
                    }
                }
            }
        }
        records.retain_mut(|m| {
            if let Place::Sown(d, arg) = m.place {
                if d == depth {
                    m.place = Place::Operand(slot);
                    return arg == 0;
                }
            }
            true
        });
    }
}
