//! Only a live selector can need the reads behind a pending condition.
//! The matcher has already selected and substituted this guard. Record
//! issued lookups rather than walking unevaluated arms or running a guard
//! again. Consume the evidence at this exact selector completion.
use super::*;

#[cfg(test)]
mod tests;
use crate::runtime::vm::{
    bytecode::{Instruction, Program},
    guest::Op,
};

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm) struct Watch {
    test: usize,
    pub(in crate::runtime::vm::machine::settled) decisions: Vec<Fact>,
    scopes: Option<(usize, usize)>,
    deferred: usize,
    pub(in crate::runtime::vm::machine::settled) reads: Vec<Expr>,
}

// A direct answer may issue no lookups at all. Retain its depth so
// even a rejection with no reads contributes its original call, but
// allocate the stack only for actual observations or nested tests.
#[derive(Default, rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm::machine::settled) enum Watches {
    #[default]
    Idle,
    Pending(usize),
    Recording(Vec<Watch>),
}

impl Watches {
    pub(in crate::runtime::vm::machine::settled) fn is_empty(&self) -> bool {
        match self {
            Self::Idle => true,
            Self::Pending(_) => false,
            Self::Recording(v) => v.is_empty(),
        }
    }

    fn retain(&mut self, keep: impl Fn(usize) -> bool) {
        match self {
            Self::Pending(test) if !keep(*test) => *self = Self::Idle,
            Self::Recording(v) => v.retain(|w| keep(w.test)),
            _ => (),
        }
    }

    fn start(&mut self, depth: usize) {
        match self {
            Self::Idle => *self = Self::Pending(depth),
            Self::Pending(test) if *test != depth => {
                *self = Self::Recording(vec![Watch::new(*test), Watch::new(depth)]);
            }
            Self::Recording(v) if !v.last().is_some_and(|w| w.test == depth) => {
                v.push(Watch::new(depth));
            }
            _ => (),
        }
    }

    fn observe(&mut self, depth: usize) -> &mut [Watch] {
        if let Self::Pending(test) = *self {
            if depth >= test {
                *self = Self::Recording(vec![Watch::new(test)]);
            }
        }
        match self {
            Self::Recording(v) => v,
            _ => &mut [],
        }
    }
}

pub(in crate::runtime::vm::machine::settled) fn visit_capacity(
    watches: &Watches,
    v: &mut dyn FrameRootVisitor,
) {
    let Watches::Recording(watches) = watches else {
        return;
    };
    v.visit_vm_capacity(watches.capacity(), size_of::<Watch>());
    for watch in watches {
        v.visit_vm_capacity(watch.decisions.capacity(), size_of::<Fact>());
        v.visit_vm_capacity(watch.reads.capacity(), size_of::<Expr>());
    }
}

pub(in crate::runtime::vm::machine::settled) fn leave(watches: &mut Watches, depth: usize) {
    watches.retain(|test| test <= depth);
}

fn awaiting_selector(code: &Code, block: &Block) -> bool {
    let pc = code.last_pc;
    let start = block.sources.partition_point(|(_, end, _)| *end <= pc);
    let root = block.root.iter().map(|expr| (0, block.len(), expr));
    for (first, end, expr) in block.sources[start..]
        .iter()
        .map(|(a, b, e)| (*a, *b, e))
        .chain(root)
    {
        if first > pc {
            continue;
        }
        if let Expr::Call { head, .. } = expr {
            if expr_as_symbol(head)
                .is_some_and(|n| n.is_system_name("Part") || n.is_system_name("First"))
                && matches!(
                    block.get(end - 1),
                    Some(Instruction::Guest(Op::FinishCall(_)))
                )
            {
                return true;
            }
        }
    }
    false
}

impl Machine {
    // Leave the ordinary symbol path free of the extra pending guard copy.
    #[inline(never)]
    pub(in crate::runtime::vm) fn start_own_guard(
        &mut self,
        session: &mut Session,
        guard: crate::runtime::vm::scope::Next,
    ) -> Result<(), crate::runtime::EvalError> {
        if self.program.may_select {
            if let crate::runtime::vm::scope::Next::Eval(expr, _) = &guard {
                begin(&mut self.state, &mut self.frames, &self.program, expr);
            }
        }
        self.scope_step(session, guard)
    }
}

#[inline(never)]
pub(in crate::runtime::vm) fn begin(
    state: &mut Option<Box<State>>,
    parents: &mut [Frame],
    program: &Program,
    guard: &Expr,
) {
    let test = parents.len() + 1;
    if let Some(watches) = watch(state, parents, program) {
        if expr_as_symbol(guard).is_some() {
            if let Some(w) = watches.observe(test).last_mut() {
                w.symbol(guard);
            }
        }
    }
}

// A full structural match can reject an admitted candidate without
// issuing a guard. Keep that negative lookup for a pending selector too.
pub(in crate::runtime::vm) fn missed(
    state: &mut Option<Box<State>>,
    parents: &mut [Frame],
    program: &Program,
) {
    let _ = watch(state, parents, program);
}

#[inline(never)]
fn watch<'a>(
    state: &'a mut Option<Box<State>>,
    parents: &mut [Frame],
    program: &Program,
) -> Option<&'a mut Watches> {
    let test = parents.len() + 1;
    if !pending_selector(parents, program) {
        return None;
    }
    let watches = &mut state
        .get_or_insert_default()
        .settled
        .get_or_insert_default()
        .1;
    watches.start(test);
    Some(watches)
}

// Cache only the callers of the youngest Code we crossed. They are
// suspended at the same PCs for its entire lifetime. Its own current
// instruction and any intervening discard must be checked on every use.
fn pending_selector(parents: &mut [Frame], program: &Program) -> bool {
    use crate::runtime::vm::frames::CallerPrefix;
    let mut youngest = None;
    let mut pending = false;
    for (index, frame) in parents.iter().enumerate().rev() {
        #[cfg(test)]
        tests::visited();
        if let Frame::Scope(scope) = frame {
            use crate::runtime::vm::scope::Phase;
            if matches!(&scope.phase, Phase::Iterator(i) if i.awaiting_body() && i.collected_position().is_none())
            {
                break;
            }
        }
        let Frame::Code(code) = frame else { continue };
        let block = &program.blocks[code.block];
        if code.pc < block.len() {
            if matches!(block.get(code.pc), Some(Instruction::Discard)) {
                break;
            }
            if awaiting_selector(code, block) {
                pending = true;
                break;
            }
        }
        if let Some(known) = code.callers.selector() {
            pending = known;
            break;
        }
        youngest.get_or_insert(index);
    }
    if let Some(index) = youngest {
        if let Frame::Code(code) = &mut parents[index] {
            code.callers = CallerPrefix::new(code.callers.depth(), Some(pending));
        }
    }
    pending
}

impl Watch {
    fn new(test: usize) -> Self {
        Self {
            test,
            decisions: Vec::new(),
            scopes: None,
            deferred: 0,
            reads: Vec::new(),
        }
    }

    // A later arm or argument can write a name used by an earlier
    // decision. Preserve the values on which that decision was made.
    fn checkpoint(&mut self, s: &Session) {
        for query in self.reads.drain(self.deferred..) {
            // A temporary binding created inside this guard is gone
            // when the failed call is considered for another pass.
            if let (Some((dynamic, modules)), Some(name)) = (self.scopes, expr_as_symbol(&query)) {
                if s.dynamic_own_values
                    .iter()
                    .skip(dynamic)
                    .any(|f| f.symbol == *name)
                    || s.module_activations
                        .iter()
                        .skip(modules)
                        .any(|m| m.gensyms.contains(name))
                {
                    continue;
                }
            }
            Snapshot::extend(&mut self.decisions, s, &query);
        }
    }

    fn boundary(&mut self, instruction: &Instruction) -> bool {
        match instruction {
            Instruction::Guard(name, _) => name.is_system_name("CompoundExpression"),
            Instruction::Branch(_)
            | Instruction::LogicOperand(..)
            | Instruction::Guest(Op::Prepared(_))
            | Instruction::Define(_) => true,
            Instruction::Discard => {
                self.deferred = self.reads.len();
                false
            }
            _ => false,
        }
    }

    fn symbol(&mut self, expr: &Expr) {
        if let Expr::Atom(Atom::Symbol(_)) = expr {
            self.reads.push(expr.clone());
        }
    }

    fn call(&mut self, head: Expr, n: usize, values: &[Expr]) {
        self.symbol(&head);
        if let Some(base) = values.len().checked_sub(n) {
            let args = crate::runtime::vm::guest::user_arguments(values[base..].to_vec());
            self.reads.push(Expr::call_with_shared_args(head, args));
        }
    }

    fn observe(&mut self, code: &Code, instruction: &Instruction, values: &[Expr]) {
        match instruction {
            Instruction::Push(expr) => self.symbol(expr),
            Instruction::Call(name) => self.call(Expr::Atom(Atom::Symbol(*name)), 1, values),
            Instruction::LocalEval(i) => {
                if let Some(value) = code.locals.get(*i) {
                    self.symbol(value);
                }
            }
            Instruction::Guest(
                Op::UserCall(name, n) | Op::Primitive(name, n) | Op::Feedback(name, n, _),
            ) => self.call(Expr::Atom(Atom::Symbol(*name)), *n, values),
            Instruction::Guest(Op::Build(name, _, slots)) => {
                self.call(Expr::Atom(Atom::Symbol(*name)), slots.len(), values)
            }
            Instruction::Guest(Op::DispatchPrepared(name, slots, _)) => {
                self.call(Expr::Atom(Atom::Symbol(*name)), slots.len(), values)
            }
            Instruction::Guest(Op::Apply(n)) => {
                if let Some(i) = values.len().checked_sub(n + 1) {
                    self.call(values[i].clone(), *n, values);
                }
            }
            _ => (),
        }
    }
}

// Freeze the observed lookups at the actual rejection. A later argument
// may change their definitions before the selector reaches its producer.
pub(in crate::runtime::vm::machine::settled) fn finish(
    watches: &mut Watches,
    s: &Session,
    depth: usize,
) -> Option<Vec<Fact>> {
    let mut watch = match watches {
        Watches::Pending(test) if *test == depth => {
            *watches = Watches::Idle;
            return Some(Vec::new());
        }
        Watches::Recording(active) if active.last()?.test == depth => active.pop()?,
        _ => return None,
    };
    // A decision and the final state of the declined guard can differ.
    // Retain both if necessary. A later argument could otherwise restore
    // the old value and hide the write made by the guard itself.
    if !watch.decisions.is_empty() {
        let mut now = Vec::new();
        Snapshot::recheck(&mut now, s, &watch.decisions);
        if now != watch.decisions {
            watch.decisions.extend(now);
        }
    }
    watch.deferred = 0;
    watch.checkpoint(s);
    Some(watch.decisions)
}

pub(in crate::runtime::vm) fn declined(
    state: &mut Option<Box<State>>,
    s: &Session,
    depth: usize,
    slot: usize,
    value: &Expr,
) {
    let Some(data) = state.as_mut().and_then(|st| st.settled.as_mut()) else {
        return;
    };
    if let Some(mut facts) = finish(&mut data.1, s, depth) {
        Snapshot::extend(&mut facts, s, value);
        if data.0.is_empty() {
            data.0.reserve_exact(1);
        }
        data.0.push(Mark {
            place: Place::Operand(slot),
            path: Vec::new(),
            proof: Proof::Condition(facts),
        });
    }
}

pub(in crate::runtime::vm) fn selected(state: &mut Option<Box<State>>, depth: usize) {
    if let Some(data) = state.as_mut().and_then(|st| st.settled.as_mut()) {
        data.1.retain(|test| test != depth);
    }
}

pub(in crate::runtime::vm) fn evaluating(
    state: &mut Option<Box<State>>,
    depth: usize,
    expr: &Expr,
) {
    if expr_as_symbol(expr).is_some() {
        requested(state, depth, expr);
    }
}

pub(in crate::runtime::vm) fn requested(
    state: &mut Option<Box<State>>,
    depth: usize,
    value: &Expr,
) {
    let Some(data) = state.as_mut().and_then(|st| st.settled.as_mut()) else {
        return;
    };
    if !matches!(value, Expr::Call { .. } | Expr::Atom(Atom::Symbol(_))) {
        return;
    }
    for watch in data.1.observe(depth) {
        if depth >= watch.test {
            if let Expr::Call { head, .. } = value {
                watch.symbol(head);
                watch.reads.push(value.clone());
            } else {
                watch.symbol(value);
            }
        }
    }
}

// A discarded side effect need not be repeated just because it updated
// its own counter. Keep its lookups for comparison after rejection, since
// a later argument can still supply a definition for a missing helper.
fn discarded(block: &Block, pc: usize) -> bool {
    let first = block.sources.partition_point(|(_, end, _)| *end <= pc);
    block.sources[first..].iter().any(|(start, end, _)| {
        *start <= pc && matches!(block.get(*end), Some(Instruction::Discard))
    })
}

pub(in crate::runtime::vm) fn close_scope(
    state: &mut Option<Box<State>>,
    s: &Session,
    depth: usize,
) {
    if let Some(data) = state.as_mut().and_then(|st| st.settled.as_mut()) {
        let Watches::Recording(watches) = &mut data.1 else {
            return;
        };
        for watch in watches {
            if depth >= watch.test {
                watch.checkpoint(s);
            }
        }
    }
}

#[inline(never)]
pub(in crate::runtime::vm) fn issuing(
    state: &mut Option<Box<State>>,
    s: &Session,
    parents: &[Frame],
    program: &Program,
    code: &Code,
    instruction: &Instruction,
    values: &[Expr],
) {
    let Some(data) = state.as_mut().and_then(|st| st.settled.as_mut()) else {
        return;
    };
    for watch in data.1.observe(parents.len()) {
        if parents.len() >= watch.test {
            watch
                .scopes
                .get_or_insert((s.dynamic_own_values.len(), s.module_activations.len()));
            if watch.boundary(instruction)
                && watch.reads.len() > watch.deferred
                && !discarded(&program.blocks[code.block], code.pc)
                && !parents[watch.test..].iter().any(|parent| match parent {
                    Frame::Code(c) => discarded(&program.blocks[c.block], c.last_pc),
                    _ => false,
                })
            {
                watch.checkpoint(s);
            }
            watch.observe(code, instruction, values);
        }
    }
}
