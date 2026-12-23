//! Postorder compilation gives inner ranges first. Reverse ties at the
//! same entry PC so the VM enters an owner before its first operand.
use super::super::{
    bytecode::{Block, Redirect},
    frames::Code,
};
use super::*;
use rum_core::{Atom, Expr};

#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm) enum Site {
    Atom,
    Symbol(Symbol),
    Call,
    Head,
    Dispatch,
    Arguments,
    Argument,
    Item,
    Guard(usize),
}

impl Site {
    pub(in crate::runtime::vm) fn evaluation(expr: &Expr) -> Self {
        match expr {
            Expr::Call { .. } => Self::Call,
            Expr::Atom(Atom::Symbol(symbol)) => Self::Symbol(*symbol),
            _ => Self::Atom,
        }
    }
}

pub(in crate::runtime::vm) type Range = (usize, usize, Site);

#[derive(Default, rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm) struct Plan {
    sites: Vec<Vec<Range>>,
}

impl Plan {
    pub(in crate::runtime::vm) fn install(&mut self, block: usize, mut ranges: Vec<Range>) {
        ranges.retain(|(start, end, _)| end > start);
        ranges.reverse();
        ranges.sort_by_key(|&(start, ..)| start);
        self.sites.resize_with(block + 1, Vec::new);
        self.sites[block] = ranges;
    }

    fn ranges(&self, block: usize, pc: usize) -> &[Range] {
        let Some(sites) = self.sites.get(block) else {
            return &[];
        };
        let rest = &sites[sites.partition_point(|&(start, ..)| start < pc)..];
        &rest[..rest.partition_point(|&(start, ..)| start == pc)]
    }

    pub(in crate::runtime::vm) fn guard_arity(&self, block: usize, pc: usize) -> Option<usize> {
        self.ranges(block, pc)
            .iter()
            .find_map(|&(_, _, site)| match site {
                Site::Guard(arity) => Some(arity),
                _ => None,
            })
    }

    pub(in crate::runtime::vm) fn transfers_arguments(
        &self,
        block: usize,
        next: usize,
        end: usize,
    ) -> bool {
        next == end
            || self
                .ranges(block, next)
                .iter()
                .any(|&(_, stop, site)| stop + 1 == end && matches!(site, Site::Arguments))
    }

    #[cfg(test)]
    pub(in crate::runtime::vm) fn has_ranges(&self, block: usize) -> bool {
        self.sites
            .get(block)
            .is_some_and(|ranges| !ranges.is_empty())
    }

    pub(in crate::runtime::vm) fn truncate(&mut self, blocks: usize) {
        self.sites.truncate(blocks);
    }

    pub(in crate::runtime::vm) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        v.visit_vm_capacity(self.sites.capacity(), size_of::<Vec<Range>>());
        for sites in &self.sites {
            v.visit_vm_capacity(sites.capacity(), size_of::<Range>());
        }
    }
}

impl Active {
    pub(in crate::runtime::vm) fn application_arguments(&mut self, s: &Session, depth: usize) {
        self.arguments(s, depth, End::Frame);
    }

    fn arguments(&mut self, s: &Session, depth: usize, end: End) {
        self.phase(
            s,
            depth,
            end,
            Phase::CallStagePrepareArguments,
            Outcome::None,
        );
        self.phase(s, depth, end, Phase::PrepareArgumentsTotal, Outcome::Ok);
    }

    fn dispatch(&mut self, s: &Session, depth: usize, end: End) {
        self.phase(
            s,
            depth,
            end,
            Phase::EvaluateCallResumeAfterHead,
            Outcome::Ok,
        );
        self.phase(s, depth, end, Phase::EvaluateCallDispatch, Outcome::Ok);
    }

    fn evaluate(
        &mut self,
        s: &Session,
        depth: usize,
        end: End,
        site: Site,
        root: bool,
        pass: usize,
    ) {
        use Phase::*;
        // A revisit is another pass within the parent's fixed point. An
        // inline operand has a fast-path owner until the operand answers.
        if root && pass == 1 {
            s.record_profile_evaluate_entry();
            self.phase(s, depth, End::Frame, EvaluateTotal, Outcome::Ok);
        }
        let (fast, inner) = match site {
            Site::Call => (EvaluateAtomFastPathCall, Some(EvaluateInnerUnstableCall)),
            Site::Symbol(name) if !s.symbol_is_atom_evaluation_stable_uncached(&name) => (
                EvaluateAtomFastPathUnstableSymbol,
                Some(EvaluateInnerUnstableSymbol),
            ),
            Site::Symbol(_) => (EvaluateAtomFastPathStableSymbol, None),
            _ => (EvaluateAtomFastPathAtom, None),
        };
        if !root {
            self.phase(s, depth, end, EvaluateAtomFastPathTotal, Outcome::Ok);
            self.phase(s, depth, end, fast, Outcome::Ok);
        }
        if let Some(inner) = inner {
            self.phase(s, depth, end, EvaluateOnceUnstable, Outcome::Ok);
            self.phase(s, depth, end, EvaluateInnerUnstableTotal, Outcome::Ok);
            self.phase(s, depth, end, inner, Outcome::Ok);
            if matches!(site, Site::Call) {
                self.phase(s, depth, end, EvaluateCallTotal, Outcome::Ok);
            }
        }
    }

    pub(in crate::runtime::vm) fn complete_pass(&mut self, depth: usize, pc: usize) {
        self.close_while(
            |e| e.depth == depth && matches!(e.end, End::Pc(stop) if pc >= stop),
            None,
        );
    }

    #[cold]
    pub(in crate::runtime::vm) fn instruction<'b>(
        &mut self,
        s: &Session,
        plan: &Plan,
        code: &Code,
        block: &'b Block,
        depth: usize,
        forwarded: Option<usize>,
    ) -> Result<Option<Redirect<'b>>, EvalError> {
        let pc = code.pc;
        if !profiling::lexical_profile_enabled() {
            return block.check_issue(s, pc);
        }
        let sites = plan.ranges(code.block, pc);
        // Only this delivery can forward an already completed operand.
        // Keep enclosing arguments and parent phases. Leave the reusable
        // plan complete for the next occurrence at the same instruction.
        let sites = match forwarded.and_then(|end| {
            sites
                .iter()
                .position(|&(_, stop, site)| stop == end && matches!(site, Site::Call))
        }) {
            Some(limit) => &sites[..limit],
            None => sites,
        };
        let mut checked = false;
        for (i, &(_, end, site)) in sites.iter().enumerate() {
            let end = End::Pc(end);
            match site {
                Site::Atom | Site::Symbol(_) | Site::Call => {
                    self.evaluate(s, depth, end, site, i == 0 && pc == 0, code.passes);
                    if matches!(site, Site::Call)
                        && !matches!(sites.get(i + 1), Some((_, _, Site::Head)))
                    {
                        // Compact heads share an issue guard at this PC.
                        // Resolve it before opening any speculative operands.
                        if !checked {
                            self.phase(
                                s,
                                depth,
                                End::Probe,
                                Phase::EvaluateCallHeadEval,
                                Outcome::Ok,
                            );
                            let issue = block.check_issue(s, pc);
                            self.close(depth, End::Probe, issue.as_ref().err());
                            checked = true;
                            if let Some(redirect) = issue? {
                                return Ok(Some(redirect));
                            }
                        }
                        self.dispatch(s, depth, end);
                    }
                }
                Site::Head => self.phase(s, depth, end, Phase::EvaluateCallHeadEval, Outcome::Ok),
                Site::Dispatch => self.dispatch(s, depth, end),
                Site::Arguments => self.arguments(s, depth, end),
                Site::Argument => self.phase(
                    s,
                    depth,
                    end,
                    Phase::PrepareArgumentsEvaluateArg,
                    Outcome::Ok,
                ),
                Site::Item => {
                    self.phase(s, depth, end, Phase::CompoundItemEvaluate, Outcome::Ok);
                    self.phase(s, depth, end, Phase::CompoundItemSuspend, Outcome::Ok);
                }
                Site::Guard(_) => {} // Open only after capability admission.
            }
        }
        if checked {
            Ok(None)
        } else {
            block.check_issue(s, pc)
        }
    }
}

#[cfg(test)]
mod tests;
