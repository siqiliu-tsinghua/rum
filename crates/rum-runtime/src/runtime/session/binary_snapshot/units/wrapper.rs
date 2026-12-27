//! Check the original, unsubstituted wrapper. Source labels can be reused
//! by different units. Each declaration or binding is resolved once to an
//! exact symbol index, with a per-unit stamp to avoid clearing the table.

use super::super::rows::Kind;
use super::{Budget, Index, Node, Pending, Phase, Result, SYSTEM_CONTEXT, Tree, Unit, Units};
use crate::runtime::{Attribute, AttributeSet};
use defaults::Defaults;

mod defaults;
mod grammar;

struct Assignment<'tree, 'wire> {
    owner: usize,
    kind: Kind,
    delayed: bool,
    lhs: Tree<'tree, 'wire>,
    rhs: Tree<'tree, 'wire>,
}

#[derive(Clone, Copy, Default)]
struct Binding {
    stamp: usize,
    target: usize,
    private: bool,
    attributes: AttributeSet,
    own: bool,
    rule: bool,
}

struct Bindings {
    stamp: usize,
    entries: Vec<Binding>,
}

impl Bindings {
    #[inline]
    fn get(&self, source: usize) -> Option<Binding> {
        let b = self.entries[source];
        (b.stamp == self.stamp).then_some(b)
    }

    #[inline]
    fn writable(&mut self, source: usize) -> Result<&mut Binding> {
        let binding = &mut self.entries[source];
        if binding.stamp != self.stamp {
            return Err("unbound package target");
        }
        if binding.attributes.contains(Attribute::Protected) {
            return Err("protected package target");
        }
        Ok(binding)
    }
}

pub(super) fn derive<'a, const VERSION: u16>(
    units: &mut Units<'a>,
    index: &Index<'a>,
    rows: &mut Vec<Pending<'a>>,
    owners: &mut [bool],
    budget: &Budget<VERSION>,
) -> Result<()> {
    let mut entries = budget.vec(index.keys.len())?;
    entries.resize(index.keys.len(), Binding::default());
    let mut bindings = Bindings { stamp: 0, entries };
    let mut defaults = Defaults::default();
    for unit in &units.records {
        budget.poll(Phase::Wrapper)?;
        bindings.stamp += 1;
        let (context, mut args) = declarations(unit, index, budget)?;
        let source = |i| {
            index
                .index((context, index.get(i)?.1, 0))
                .map_err(|_| "missing package source symbol")
        };
        for &i in unit.public.iter().chain(&unit.scope).chain(&unit.private) {
            budget.poll(Phase::Wrapper)?;
            let entry = &mut bindings.entries[source(i)?];
            if entry.stamp == bindings.stamp {
                return Err("overlapping package tiers");
            }
            *entry = Binding {
                stamp: bindings.stamp,
                target: i,
                private: super::sealed(index.get(i)?.2),
                ..Binding::default()
            };
        }
        while let Some(arg) = Tree::pop(&mut args) {
            budget.poll(Phase::Wrapper)?;
            if matches!(
                arg.call().and_then(|(head, ..)| head.system(index)),
                Some("Public" | "PackageScope")
            ) {
                continue;
            }
            forms(arg, index, &mut bindings, &mut defaults, budget)?;
        }
        for &i in &unit.private {
            budget.poll(Phase::Wrapper)?;
            let b = bindings.entries[source(i)?];
            if !b.attributes.is_empty() {
                budget.push(&mut units.attributes, (i, b.attributes))?;
            } else if !b.own && !b.rule {
                return Err("unbound private slot");
            }
        }
    }
    budget.discard(bindings.entries)?;
    defaults.append(rows, owners, index, budget)
}

// A declaration witnesses the original current context. No context lookup,
// parsing or symbol construction is needed to check the binding set.
fn declarations<'tree, 'a, const VERSION: u16>(
    unit: &'tree Unit<'a>,
    index: &Index<'a>,
    budget: &Budget<VERSION>,
) -> Result<(&'a str, &'tree [Node<'a>])> {
    for &token in &unit.wrapper {
        budget.poll(Phase::Wrapper)?;
        if let Node::Symbol(i) = token {
            if super::sealed(index.get(i)?.2) {
                return Err("sealed link in unrewritten wrapper");
            }
        }
    }
    let (head, mut args, _) = Tree(&unit.wrapper)
        .call()
        .ok_or("invalid package wrapper")?;
    if head.system(index) != Some("DefinePackage")
        || !matches!(Tree::pop(&mut args), Some(Tree([Node::String(ctx)])) if *ctx == unit.context)
    {
        return Err("invalid package wrapper");
    }
    let mut rest = args;
    let mut public = Some(unit.public.as_slice());
    let mut scope = Some(unit.scope.as_slice());
    let mut context = None;
    while let Some(arg) = Tree::pop(&mut rest) {
        budget.poll(Phase::Wrapper)?;
        let Some((head, list, arity)) = arg.call() else {
            continue;
        };
        let tier = match head.system(index) {
            Some("Public") => public.take(),
            Some("PackageScope") => scope.take(),
            _ => continue,
        }
        .ok_or("duplicate tier declaration")?;
        let (head, mut names, count) = Tree(list).call().ok_or("invalid tier declaration")?;
        if arity != 1 || head.system(index) != Some("List") || count != tier.len() {
            return Err("invalid tier declaration");
        }
        for &i in tier {
            budget.poll(Phase::Wrapper)?;
            let s = Tree::pop(&mut names)
                .and_then(Tree::symbol)
                .ok_or("invalid declaration name")?;
            let (ctx, name, id) = index.get(s)?;
            if id != 0
                || ctx == SYSTEM_CONTEXT
                || context.is_some_and(|prior| prior != ctx)
                || name != index.get(i)?.1
            {
                return Err("inconsistent tier declaration");
            }
            context = Some(ctx);
        }
    }
    if public.is_some_and(|v| !v.is_empty()) || scope.is_some_and(|v| !v.is_empty()) {
        return Err("missing tier declaration");
    }
    Ok((context.ok_or("sealed packages are not supported")?, args))
}

fn forms<'a, const VERSION: u16>(
    arg: Tree<'_, 'a>,
    index: &Index<'a>,
    bindings: &mut Bindings,
    defaults: &mut Defaults<'a>,
    budget: &Budget<VERSION>,
) -> Result<()> {
    let mut forms = arg.0;
    while !forms.is_empty() {
        budget.poll(Phase::Wrapper)?;
        let start = forms;
        let form = Tree::pop(&mut forms).ok_or("missing package form")?;
        if form.system(index) == Some("Null") {
            continue;
        }
        let (head, mut args, arity) = form.call().ok_or("unsupported package form")?;
        let op = head.system(index).ok_or("unsupported package form")?;
        if op == "CompoundExpression" {
            // Drop the call and its System head. Its arguments are now
            // adjacent to the enclosing compound's next sibling.
            forms = &start[2..];
            continue;
        }
        if arity != 2 {
            return Err("unsupported package form");
        }
        let lhs = Tree::pop(&mut args).ok_or("missing package target")?;
        let rhs = Tree(args);
        match op {
            "SetAttributes" => grammar::attributes(lhs, rhs, index, bindings, budget)?,
            "Set" | "SetDelayed" => {
                let delayed = op == "SetDelayed";
                let (owner, kind) = grammar::target(lhs, index, bindings, budget)?;
                let own = kind == Kind::Own;
                if !delayed && (!own || !grammar::literal(rhs, index, budget)?) {
                    return Err("dynamic package initializer");
                }
                let b = bindings.writable(owner)?;
                if b.own || (own && b.rule) {
                    return Err("ambiguous package assignment");
                }
                b.own |= own;
                b.rule |= !own;
                if b.private {
                    let assignment = Assignment {
                        owner: b.target,
                        kind,
                        delayed,
                        lhs,
                        rhs,
                    };
                    defaults.add(assignment, index, bindings, budget)?;
                }
            }
            _ => return Err("unsupported package form"),
        }
    }
    Ok(())
}
