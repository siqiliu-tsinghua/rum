//! A pass over a rebuilt parent still issues its head and every other
//! operand. The compiler already records each active call's half-open
//! instruction interval. Locate it by operand position, never by value.
use super::*;
use crate::runtime::vm::bytecode::Instruction;
use crate::runtime::vm::guest::Op;

fn range(block: &Block, at: Option<usize>) -> Option<(usize, usize, &Expr)> {
    match at {
        Some(i) => block.sources.get(i).map(|(a, b, v)| (*a, *b, v)),
        None => Some((0, block.len(), block.root.as_ref()?)),
    }
}

/// Held control instructions put jumps and discards between otherwise
/// ordinary child ranges. Match *direct* calls in argument order. A held
/// compiler fallback or a splice can change that correspondence, so
/// require a complete match before using any of these positions.
fn control_child(
    block: &Block,
    start: usize,
    mut next: usize,
    args: &[Expr],
    index: usize,
) -> Option<usize> {
    let mut selected = None;
    for (i, child) in args.iter().enumerate().rev() {
        if !matches!(child, Expr::Call { .. }) {
            continue;
        }
        next = next.checked_sub(1)?;
        let from = block.sources[next].0;
        if from < start {
            return None;
        }
        if index == i {
            selected = Some(next);
        }
        while next > 0 && block.sources[next - 1].0 >= from {
            next -= 1;
        }
    }
    if next > 0 && block.sources[next - 1].0 >= start {
        return None;
    }
    selected
}

/// Sources are in postorder. Starting at the parent instruction, step
/// backwards by whole child ranges or single held and atomic operands.
/// A literal must wait for its owner to decide if it will ever be run.
fn locate(
    block: &Block,
    depth: usize,
    path: &[usize],
    redirect: Option<(usize, usize)>,
) -> Option<Place> {
    use Instruction::*;
    let mut at = None;
    let mut next = block.sources.len();
    let mut path = path.iter().rev().copied().peekable();
    while path.len() > 0 {
        let (start, end, parent) = range(block, at)?;
        let Expr::Call { head, args } = parent else {
            return None;
        };
        let mut pc = end.checked_sub(1)?;
        if let Some(name) = crate::runtime::expr_as_symbol(head).filter(|n| {
            n.is_system()
                && matches!(
                    n.name(),
                    "CompoundExpression" | "If" | "Which" | "And" | "Or" | "Nand" | "Nor"
                )
        }) {
            let stop = end - usize::from(matches!(block.get(pc)?, TracePass(_)));
            if block
                .get(start..stop)?
                .iter()
                .any(|op| matches!(op, Guard(n, dest) if n==name && *dest==stop))
            {
                next = control_child(block, start, next, args, path.next()?)?;
                at = Some(next);
                continue;
            }
        }
        while matches!(block.get(pc)?, TracePass(_) | Guest(Op::FinishCall(_))) {
            pc = pc.checked_sub(1)?;
        }
        if path.peek() == Some(&HEAD) {
            path.next();
            if matches!(block.get(pc)?, Guest(Op::Apply(_))) {
                pc = (start..pc).rev().find(|&i| {
                    matches!(block.get(i),
                   Some(Guest(Op::PrepareArguments(_,end))) if *end==pc || *end==pc+1)
                })?;
            }
            if !matches!(block.get(pc)?, Guest(Op::PrepareArguments(..))) {
                return None;
            }
            if next > 0 && block.sources[next - 1].1 == pc {
                next -= 1;
                at = Some(next);
                continue;
            }
            return Some(Place::Held(depth, pc.checked_sub(1)?, path.len()));
        }
        // Live attributes can bypass this application's speculative Apply.
        // Keep only the suffix inside its arguments, including the slot.
        if let Some((resolve, stop)) = redirect {
            if pc + 1 == stop && matches!(block.get(pc)?, Guest(Op::Apply(_))) {
                return Some(Place::Held(depth, resolve, path.len()));
            }
        }
        let count = match block.get(pc)? {
            Each(..) => args.len(),
            List(_, n, _)
            | Plus(_, n)
            | Guest(
                Op::Feedback(_, n, _) | Op::Apply(n) | Op::Primitive(_, n) | Op::UserCall(_, n),
            ) => *n,
            Guest(Op::Build(_, _, slots)) => slots.len(),
            Guest(Op::DispatchPrepared(_, splice, _)) => splice.len(),
            Guest(Op::Prepared(_) | Op::PrepareArguments(..) | Op::Function(_)) => {
                return Some(Place::Held(depth, pc, path.len()));
            }
            Guest(Op::RuleAtKey(_)) => 2,
            Call(_) => 1,
            _ => return None,
        };
        let index = path.next().filter(|i| *i < count && count == args.len())?;
        // A compiled callback has a separate block. Save its body
        // position until this specific traversal is actually admitted.
        if matches!(block.get(pc)?, Each(..)) && index == 0 {
            let Expr::Call { args, .. } = args.first()? else {
                return None;
            };
            if path.peek().copied()? != args.len().checked_sub(1)? {
                return None;
            }
            return Some(Place::Held(depth, pc, path.len()));
        }
        if let Guest(Op::Build(_, attrs, slots)) = block.get(pc)? {
            let mode = slots.get(index)?.0;
            let stripped = mode == crate::runtime::CallArgumentMode::StrippedUnevaluated
                || attrs.hold_attribute().holds_argument(index)
                    && mode == crate::runtime::CallArgumentMode::Evaluate;
            if stripped && path.next() != Some(0) {
                return None;
            }
        }
        let mut child = None;
        for i in (index..count).rev() {
            if next > 0 && block.sources[next - 1].1 == pc {
                next -= 1;
                let from = block.sources[next].0;
                if from < start {
                    return None;
                }
                if i == index {
                    child = Some(next);
                    break;
                }
                while next > 0 && block.sources[next - 1].0 >= from {
                    next -= 1;
                }
                pc = from;
            } else {
                pc = pc.checked_sub(1).filter(|i| *i >= start)?;
                if i == index && matches!(block.get(pc)?, Guest(Op::Literal(_)) | EvaluateHeld(..))
                {
                    return Some(Place::Held(depth, pc, path.len()));
                }
            }
        }
        at = Some(child?);
    }
    Some(Place::Source(depth, at))
}

impl Machine {
    // Stripping Unevaluated may expose a call that has never run.
    // Let the existing changed-pass path evaluate that active operand.
    // A held First default stays held even if it has the same spelling.
    fn exposed_input(&self, s: &mut Session) -> bool {
        let Some(Frame::Code(code)) = self.frames.last() else {
            return false;
        };
        let block = &self.program.blocks[code.block];
        let Some(Instruction::Guest(Op::FinishCall(source))) = block.get(code.last_pc) else {
            return false;
        };
        let Expr::Call { head, args } = &source.expr else {
            return false;
        };
        let Some(name) = crate::runtime::expr_as_symbol(head) else {
            return false;
        };
        if !name.is_system_name("Part") && !name.is_system_name("First") {
            return false;
        }
        let hold = s.attribute_set_for_symbol(name).hold_attribute();
        args.iter().enumerate().any(|(i, arg)| {
            if hold.holds_argument(i) {
                return false;
            }
            let Some(input @ Expr::Call { .. }) = crate::runtime::unevaluated_wrapper_arg(arg)
            else {
                return false;
            };
            !crate::runtime::vm::guest::hostable_call_is_stable(s, input)
        })
    }

    pub(in crate::runtime::vm) fn settled_root(&mut self, s: &mut Session, value: &Expr) -> bool {
        let slot = self.values.len();
        let mut complete = false;
        let exposed = self.exposed_input(s);
        let Some(records) = marks(&mut self.state) else {
            return false;
        };
        records.retain(|m| {
            if m.place != Place::Operand(slot) || !m.path.is_empty() {
                return true;
            }
            if matches!(m.proof, Proof::Condition(_)) {
                return true;
            }
            complete = !exposed && m.proof.valid(s, value);
            complete
        });
        complete
    }

    pub(in crate::runtime::vm) fn settle_operands(&mut self) {
        let slot = self.values.len();
        let depth = self.frames.len();
        let Some(records) = marks(&mut self.state) else {
            return;
        };
        let block = match self.frames.last() {
            Some(Frame::Code(code)) => Some(&self.program.blocks[code.block]),
            Some(Frame::Literal(Some(_))) => None,
            Some(Frame::Scope(scope)) if scope.pending.is_some() => None,
            _ => return,
        };
        records.retain_mut(|m| {
            if m.place != Place::Operand(slot) {
                return true;
            }
            let Some(block) = block else {
                m.place = Place::Pending(depth);
                return true;
            };
            let Some(place) = locate(block, depth, &m.path, None) else {
                return false;
            };
            m.place = place;
            true
        });
    }
}

/// An application can skip its inlined arguments after resolving the head.
/// Rehome only occurrences owned by the skipped interval. The prepared
/// cursor visits these children separately using the existing held path.
pub(in crate::runtime::vm) fn redirect(
    state: &mut Option<Box<State>>,
    depth: usize,
    block: &Block,
    pc: usize,
    end: usize,
) {
    if pc + 1 >= end {
        return;
    }
    let Some(records) = marks(state) else { return };
    for m in records {
        let inside = match m.place {
            Place::Source(d, at) if d == depth => {
                range(block, at).is_some_and(|(a, b, _)| pc < a && b <= end)
            }
            Place::Held(d, at, _) if d == depth => pc < at && at < end,
            _ => false,
        };
        if !inside {
            continue;
        }
        if let Some(target @ Place::Held(_, at, _)) = locate(block, depth, &m.path, Some((pc, end)))
        {
            if at == pc {
                m.place = target;
            }
        }
    }
}

pub(in crate::runtime::vm) fn forwarded(
    state: &mut Option<Box<State>>,
    s: &Session,
    depth: usize,
    block: &Block,
    pc: usize,
) -> Option<usize> {
    let records = marks(state)?;
    let mut end = None;
    records.retain(|m| {
        let Place::Source(d, at) = m.place else {
            return true;
        };
        if d != depth {
            return true;
        }
        let Some((start, stop, value)) = range(block, at) else {
            return false;
        };
        if start != pc {
            return true;
        }
        if !m.proof.valid(s, value) {
            return false;
        }
        end = Some(stop.max(end.unwrap_or_default()));
        true
    });
    end
}

pub(in crate::runtime::vm) fn skip(
    state: &mut Option<Box<State>>,
    depth: usize,
    block: &Block,
    code: &mut Code,
    values: &mut Vec<Expr>,
) -> bool {
    let Some(records) = marks(state) else {
        return false;
    };
    let Some((prefix, (start, end, value))) = records
        .iter()
        .filter_map(|m| {
            let Place::Source(d, at) = m.place else {
                return None;
            };
            if d != depth {
                return None;
            }
            let interval = range(block, at)?;
            (interval.0 == code.pc).then_some((m.path.len(), interval))
        })
        .max_by_key(|(_, interval)| interval.1)
    else {
        return false;
    };
    // A settled parent can itself contain settled children. Preserve
    // those proofs in case only the outer selector changes later.
    for m in records {
        let contained = match m.place {
            Place::Source(d, at) if d == depth => {
                range(block, at).is_some_and(|(a, b, _)| a >= start && b <= end)
            }
            Place::Held(d, pc, _) if d == depth => (start..end).contains(&pc),
            _ => false,
        };
        if contained {
            m.place = Place::Operand(values.len());
            m.path.truncate(m.path.len().saturating_sub(prefix));
        }
    }
    values.push(value.clone());
    code.pc = end;
    code.last_pc = end - 1;
    while block
        .completions
        .get(code.next_completion)
        .is_some_and(|(first, last, _)| *last < end || (*last == end && *first >= start))
    {
        code.next_completion += 1;
    }
    true
}
