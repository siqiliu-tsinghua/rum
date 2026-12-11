use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Snapshot {
    values: usize,
    frames: usize,
    blocks: usize,
    temporaries: (usize, usize),
    watermark: (usize, usize),
    cache_capacities: (usize, usize),
    stride: usize,
    calls: Vec<String>,
    attributes: std::collections::BTreeMap<Symbol, AttributeSet>,
    symbols: Vec<(Symbol, u64, bool)>,
    owner_bytes: Vec<(&'static str, usize)>,
}

pub(super) fn snapshot(m: &Machine, s: &Session) -> Snapshot {
    let mut calls: Vec<_> = s
        .call_stability_cache
        .values()
        .map(|e| {
            format!(
                "{:?} {:?} {} {} {:?} {:?}",
                e.head, e.args, e.generation, e.stable, e.bloom, e.dirty_snapshot
            )
        })
        .collect();
    calls.sort();
    let mut symbols: Vec<_> = s
        .stable_symbol_cache
        .iter()
        .map(|(&k, e)| (k, e.generation, e.stable))
        .collect();
    symbols.sort();
    Snapshot {
        values: m.values.capacity(),
        frames: m.frames.capacity(),
        blocks: m.program.blocks.capacity(),
        temporaries: (
            m.program.temporaries.len(),
            m.program.temporaries.capacity(),
        ),
        watermark: m.program.watermark(),
        cache_capacities: (
            s.call_stability_cache.capacity(),
            s.stable_symbol_cache.capacity(),
        ),
        stride: s.stability_native_stack_poll_counter as usize,
        attributes: s
            .attribute_set_cache
            .iter()
            .map(|(&k, &v)| (k, v))
            .collect(),
        calls,
        symbols,
        owner_bytes: MemoryOwner::ALL
            .iter()
            .map(|&o| (o.name(), s.walked_memory_owner_bytes(o)))
            .collect(),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Caller {
    pub(super) roots: Vec<Expr>,
    symbols: Vec<Symbol>,
    pub(super) capacities: Vec<(usize, usize)>,
}

impl FrameRootVisitor for Caller {
    fn visit_expr(&mut self, expr: &Expr) {
        self.roots.push(expr.clone());
    }
    fn visit_symbol(&mut self, name: &Symbol) {
        self.symbols.push(*name);
    }
    fn visit_vm_capacity(&mut self, slots: usize, stride: usize) {
        self.capacities.push((slots, stride));
    }
}

pub(super) fn caller(m: &Machine) -> Caller {
    let Some(Frame::Reconstruct(c)) = m.frames.first() else {
        panic!("missing matcher caller")
    };
    let mut observation = Caller::default();
    c.trace_roots(&mut observation);
    c.visit_capacity(&mut observation);
    observation
}
