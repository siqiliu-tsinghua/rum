//! Align fresh binder identities when comparing two independent rum sessions.

use std::collections::HashMap;

use rum_core::{Atom, Expr, Symbol};
use rum_runtime::{RuleApplicationSource, TraceEvent};

use super::frames::Event;

pub(super) fn compare_calls(vm: &[Event], runtime: &[TraceEvent]) {
    let vm_calls: Vec<_> = vm
        .iter()
        .filter_map(|event| match event {
            Event::Call(name, arg) => Some(Expr::call(
                Expr::Atom(Atom::Symbol(*name)),
                vec![arg.clone()],
            )),
            _ => None,
        })
        .collect();
    let runtime_calls: Vec<_> = runtime
        .iter()
        .filter_map(|event| match event {
            TraceEvent::RuleApplied {
                source: RuleApplicationSource::DownValue,
                input,
                ..
            } => Some(input.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(vm_calls, runtime_calls);
}

pub(super) fn align_binders(trace: &mut [TraceEvent]) {
    let mut names = HashMap::new();
    for event in trace {
        match event {
            TraceEvent::DefinitionStored { value, .. } => *value = align(value, &mut names),
            TraceEvent::RuleApplied {
                input,
                rule,
                result,
                ..
            } => {
                *input = align(input, &mut names);
                *rule = align(rule, &mut names);
                *result = align(result, &mut names);
            }
            TraceEvent::EvaluationPass { before, after } => {
                *before = align(before, &mut names);
                *after = align(after, &mut names);
            }
        }
    }
}

// binding_substitution.rs mints these from a process-wide counter. Number
// distinct binders in first-observed order, preserving all repeated references.
const ALPHA_MARKER: u64 = 1 << 63;

fn align(expr: &Expr, names: &mut HashMap<Symbol, Symbol>) -> Expr {
    match expr {
        Expr::Atom(Atom::Symbol(s)) if s.identity().is_some_and(|id| id & ALPHA_MARKER != 0) => {
            let ordinal = names.len() as u64 + 1;
            let name = names.entry(*s).or_insert_with(|| {
                Symbol::with_identity(s.context(), s.name(), ALPHA_MARKER | ordinal)
            });
            Expr::Atom(Atom::Symbol(*name))
        }
        Expr::Call { head, args } => Expr::call(
            align(head, names),
            args.iter().map(|arg| align(arg, names)).collect(),
        ),
        _ => expr.clone(),
    }
}

#[test]
fn fresh_binder_alignment_preserves_aliasing_and_ordinary_identities() {
    let name = |id| Expr::Atom(Atom::Symbol(Symbol::with_identity("Global`", "x", id)));
    let distinct = name(ALPHA_MARKER | 5);
    let repeated = name(ALPHA_MARKER | 7);
    let mut first = HashMap::new();
    let mut second = HashMap::new();
    assert_eq!(align(&distinct, &mut first), align(&repeated, &mut second));
    assert_ne!(align(&repeated, &mut first), align(&repeated, &mut second));
    assert_ne!(align(&name(5), &mut first), align(&name(7), &mut second));
}
