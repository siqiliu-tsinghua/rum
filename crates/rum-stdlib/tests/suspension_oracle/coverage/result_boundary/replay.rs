use super::{COMPOUND, OPERATIONS};
use crate::oracle::{
    descriptors::{Checks, Fixture, Variant, accept},
    fixtures::primary,
};
use rum_core::{Expr, SharedArgs};
use rum_runtime::{BuiltinSpec, EvalError, Session, kernel_api::AccountingShadow};
use std::cell::RefCell;

// Fixture::configure and the public handler ABI both take function pointers.
// Retain each session's observation separately, including both sides of a
// reset. Tests on other threads cannot supply hits to this observer.
struct Probe {
    name: &'static str,
    configure: fn(&mut Session),
    saved: Option<BuiltinSpec>,
    entries: Vec<usize>,
    shadows: Vec<AccountingShadow>,
}

thread_local! {
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
}

fn observe_saved(s: &mut Session, head: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    let spec = PROBE.with_borrow_mut(|p| {
        let p = p.as_mut().unwrap();
        *p.entries.last_mut().unwrap() += 1;
        p.saved.unwrap()
    });
    assert_eq!(*head, Expr::system_symbol(spec.name));
    spec.handler.unwrap()(s, head, args)
}

fn force(s: &mut Session) {
    let (name, configure) = PROBE.with_borrow(|p| {
        let p = p.as_ref().unwrap();
        (p.name, p.configure)
    });
    configure(s);
    if name == COMPOUND {
        let mut limits = s.resource_limits();
        limits.eval_memory_limit = Some(1_000_000_000);
        s.set_resource_limits(limits);
        s.eval_request("1").unwrap();
        let shadow = s.accounting_shadow().unwrap();
        PROBE.with_borrow_mut(|p| p.as_mut().unwrap().shadows.push(shadow));
    } else {
        let saved = *s
            .registered_builtin_specs()
            .find(|b| b.name == name)
            .unwrap();
        PROBE.with_borrow_mut(|p| {
            let p = p.as_mut().unwrap();
            p.saved = Some(saved);
            p.entries.push(0);
        });
        s.register_builtin(BuiltinSpec {
            summary: "E2 saved native entry",
            handler: Some(observe_saved),
            ..saved
        });
    }
}

fn replay(name: &'static str, mut f: Fixture, run: impl FnOnce(&Fixture)) -> Probe {
    let prior = PROBE.replace(Some(Probe {
        name,
        configure: f.configure,
        saved: None,
        entries: Vec::new(),
        shadows: Vec::new(),
    }));
    assert!(prior.is_none());
    f.configure = force;
    run(&f);
    PROBE.take().unwrap()
}

#[test]
fn e1_variants_and_abandonment_on_native_routes() {
    let mut pairs = 0;
    let mut lifecycle = 0;
    // Make the first lost-save D1 witnesses deterministic in the two
    // independent compiled controls, even when new descriptors are added.
    let mut descriptors = primary::descriptors();
    descriptors.sort_by_key(|d| !matches!(d.id, "CompoundExpression.sequence" | "Fold.callback"));
    for d in descriptors {
        let (name, _) = d.entry.split_once('.').unwrap();
        if !OPERATIONS.iter().any(|&(op, _)| name == op) {
            continue;
        }
        for &v in d.variants {
            let f = (d.factory)(d.entry, v);
            assert_eq!(f.id, d.entry);
            let waits = f.pauses.len();
            assert_ne!(waits, 0);
            let p = replay(name, f, |f| {
                accept(f, Checks::ALL).unwrap_or_else(|e| panic!("{} {v:?} {e:?}", d.id));
            });
            if name == COMPOUND {
                assert_eq!(p.shadows.len(), 2);
                for (shadow, required) in p.shadows.iter().zip([waits, 0]) {
                    let stats = shadow.snapshot();
                    assert_eq!((stats.pushes, stats.live), (stats.pops, 0));
                    assert!(stats.suspends >= required);
                    assert_eq!(stats.suspends, stats.resumes);
                }
            } else {
                assert_eq!(p.entries, [1, 1], "native dispatch {} {v:?}", d.id);
            }
            pairs += 1;
            println!("E2 native {} {v:?} waits={waits} queued+demand PASS", d.id);
        }
        let f = (d.factory)(d.entry, Variant::Twice);
        let p = replay(name, f, |f| {
            super::lifecycle::verify(&d, f).unwrap();
            super::lifecycle::buffered(&d, f);
        });
        if name == COMPOUND {
            let waits = p
                .shadows
                .iter()
                .map(|s| s.snapshot().suspends)
                .collect::<Vec<_>>();
            println!("E2 native lifecycle sequences {waits:?}");
            assert_eq!(waits, [1, 1, 0, 2, 2, 0].repeat(2));
        } else {
            assert_eq!(p.entries, [1, 1, 0, 1, 1, 0].repeat(2), "{}", d.id);
        }
        lifecycle += 12;
    }
    assert_eq!((pairs, lifecycle), (103, 240));
    println!("E2 native variants={pairs} lifecycle={lifecycle} PASS");
}
