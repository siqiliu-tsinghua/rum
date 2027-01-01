use super::*;
use crate::runtime::{
    accounting_mode::AccountingRoute,
    core_builtin_specs,
    debug_tools::resources::{
        MemoryOwner,
        occurrence::{Bytes, session_breakdown},
    },
};
use std::mem::{offset_of, size_of};

fn check(session: &Session, label: &str, len: usize, capacity: usize) {
    let table = &session.engine.debug.bindings;
    assert_eq!(table.slots.len(), len, "{label}");
    assert_eq!(table.layout(), (capacity, 16), "{label}");
    assert_eq!(table.bytes(), 16 * capacity, "{label}");
    let vm = 3 * size_of::<usize>() + 16 * capacity;
    let owner = MemoryOwner::VmExecution;
    let observed = session_breakdown(session);
    assert_eq!(observed.field("engine"), Bytes::Exact(vm), "{label}");
    assert_eq!(session.walked_memory_owner_bytes(owner), vm, "{label}");
    let route = session.accounting_route.as_ref().unwrap();
    assert_eq!(route.owner_bytes[owner as usize], Some(vm));
    assert_eq!(route.adapters.capacity(), 0);
    assert_eq!(
        observed.total(),
        Bytes::Exact(session.checkpoint_memory_proxy_bytes().unwrap())
    );
}

#[test]
fn bindings_charge_dense_and_sparse_capacity_through_resize_and_shrink() {
    assert_eq!(size_of::<Binding>(), 16);
    assert_eq!(size_of::<Grant>(), 1);
    assert_eq!(size_of::<Bindings>(), 72);
    assert_eq!(size_of::<AccountingRoute>(), 1024);
    assert_eq!(
        (
            offset_of!(Binding, generation),
            offset_of!(Binding, id),
            offset_of!(Binding, grant),
            offset_of!(Binding, stock_extract)
        ),
        (0, 8, 12, 13)
    );
    assert_eq!(COUNT, 620);
    let mut s = Session::with_config(Default::default());
    assert!(s.accounting_route.is_none());
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    check(&s, "initial", COUNT, COUNT);
    let mut spec = *core_builtin_specs()
        .iter()
        .find(|spec| spec.name == "Extract")
        .unwrap();
    s.register_builtin(spec);
    check(&s, "dense", COUNT, COUNT);
    spec.name = "SparseProbeA";
    s.register_builtin(spec);
    check(&s, "sparse", COUNT + 1, 2 * COUNT);
    s.register_builtin(spec);
    check(&s, "replace", COUNT + 1, 2 * COUNT);
    s.bind_core_vm_builtins(|_| {});
    check(&s, "shrink", COUNT + 1, COUNT + 1);
    s.bind_core_vm_builtins(|session| {
        let mut spec = *core_builtin_specs()
            .iter()
            .find(|spec| spec.name == "Extract")
            .unwrap();
        spec.name = "SparseProbeB";
        session.register_builtin(spec);
        check(session, "during", COUNT + 2, 2 * (COUNT + 1));
    });
    check(&s, "attested", COUNT + 1, COUNT + 1);
}
