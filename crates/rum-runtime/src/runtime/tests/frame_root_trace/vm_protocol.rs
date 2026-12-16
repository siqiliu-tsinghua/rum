//! Every resumed result is decoded while its receiver is still rooted.
//! Keep VM restoration owners distinct from the native trait inventory.
use super::{matching_brace, remove_ascii_whitespace};

fn body<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(name)
        .unwrap_or_else(|| panic!("missing {name}"));
    let open = start + source[start..].find('{').unwrap();
    &source[open + 1..matching_brace(source, open).unwrap()]
}

pub(super) fn check_parked(compact: &str) {
    assert!(!compact.contains("implSuspensionFramefor"));
    assert!(!compact.contains("implFrameAbandonfor"));
    let owner = body(compact, "implParked{");
    let abandon = body(owner, "fnabandon(");
    assert_eq!(
        abandon
            .matches("FrameAbandonAction::evaluate_cleanup(")
            .count(),
        1
    );
    assert!(abandon.contains("Boundary::Scope(Retirement::Cleanup(cleanup),_)=>{FrameAbandonAction::evaluate_cleanup(cleanup.clone())}"));
    assert!(abandon.contains("Boundary::Scope(guard,_)=>{guard.restore(context);"));
    assert!(abandon.contains("profile.abandon(context.reason())"));
    assert!(
        body(owner, "fnoutput_boundary(")
            .contains("Boundary::Scope(guard,_)=>guard.output_boundary()")
    );
    let slots = remove_ascii_whitespace(include_str!("../../suspension/typed/entry.rs"));
    for arm in [
        "Value(ValueSlot::Vm(frame))",
        "Value(ValueSlot::Native(frame))",
        "Typed(frame)",
    ] {
        for op in [
            "abandon(context)",
            "output_boundary()",
            "trace_roots(visitor)",
        ] {
            let route = format!("Self::{arm}=>frame.{op}");
            assert!(slots.contains(&route), "missing {route}");
        }
    }
    let scopes = include_str!("../../vm/scope/mod.rs");
    let mut variants: Vec<_> = body(scopes, "enum Retirement {")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split(['(', ',']).next().unwrap().to_owned())
        .collect();
    variants.sort();
    super::dump("VM_RETIREMENTS", &variants);
    assert_eq!(variants, super::derived_inventory::VM_RETIREMENTS);
    let restore = body(scopes, "fn restore(&self, c: &mut AbandonmentContext");
    assert!(!restore.contains("_ =>"));
    for variant in variants {
        assert!(
            restore.contains(&format!("Self::{variant}")),
            "unclassified guard {variant}"
        );
    }
    println!(
        "vm_stateful_owner=vm/boundary.rs:Parked guards={}",
        super::derived_inventory::VM_RETIREMENTS.len()
    );
}

pub(super) fn check_delivery(driver: &str) {
    let wake = body(driver, "fnwake_receivers<");
    let deliver = body(driver, "fndeliver_slot(");
    assert_eq!(
        wake.matches("SuspendedEvaluation::consume_receiver")
            .count(),
        1
    );
    assert!(!deliver.contains("consume_receiver") && !deliver.contains("pop_front"));
    assert_eq!(deliver.matches("frame.resume(").count(), 2);
    assert!(deliver.contains("Entry::Typed(frame)=>matchframe.resume(self,&mutoutcome){Action::DecodeFailure(failure)=>Err(self.record_slot_fault(failure)),"));
    let value = body(deliver, "Entry::Value(slot)=>");
    let decoded = value
        .find(
            "decode_completion::<Expr>(outcome).map_err(|failure|self.record_slot_fault(failure))?",
        )
        .unwrap();
    for call in ["frame.resume(self,input)", "machine.wake(self,input)"] {
        assert!(
            decoded < value.find(call).unwrap(),
            "expression gate before {call}"
        );
    }
    let dispatch = wake
        .find("lettransition=self.deliver_slot(receiver,outcome)?;")
        .unwrap();
    let pop = wake.find("SuspendedEvaluation::consume_receiver").unwrap();
    let drop = wake.find("drop(completed);").unwrap();
    assert!(dispatch < pop && pop < drop);
    for finish in [
        "Transition::Finish(finalizer)=>finalizer.finish().map(Slot::Value)",
        "Transition::FinishTyped(finalizer)=>finalizer.finish()",
    ] {
        assert!(
            drop < wake.find(finish).unwrap(),
            "drop both owning arcs before {finish}"
        );
    }
    let nested = body(driver, "fnevaluate_for_receiver(");
    assert!(
        nested.find("install(&mutowner.frames,context)").unwrap()
            < nested.find("self.evaluate(expr)").unwrap()
    );
    let queue = remove_ascii_whitespace(include_str!("../../suspension/core/vm_wake.rs"));
    let consume = body(&queue, "fnconsume_receiver(");
    assert!(
        consume.contains("Entry::Value(ValueSlot::Vm(f))ifmatches!(f.role(),VmRole::Machine(_))")
    );
    assert!(consume.contains("EntryRef::Value(ValueSlot::Vm(f))"));
    assert!(consume.contains("ifmatches!(f.role(),VmRole::Scope(_))"));
    assert!(
        !queue.contains(".vm_role()"),
        "a native frame cannot claim a VM guard"
    );
}
