use super::*;
use crate::runtime::debug_tools::resources::occurrence::expression;

fn baseline(s: &Session) -> usize {
    let total = session_breakdown(s).total().ceiling_bytes();
    assert_eq!(s.checkpoint_memory_proxy_bytes(), Some(total));
    total
}

#[test]
fn same_test_projection_counts_cloned_strings_shared_calls_and_slot_bytes() {
    let mut s = armed();
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    let mut text = String::with_capacity(16384);
    text.push('t');
    let mut args = Vec::with_capacity(129);
    args.push(Expr::string(text));
    let nested = Expr::call(Expr::system_symbol("List"), args);
    let mut other = String::with_capacity(8192);
    other.push('x');
    let flat = Expr::string(other);
    let roots = [&flat, &nested, &nested];
    let slots = 42 * size_of::<Expr>();
    let need = slots
        + roots
            .iter()
            .map(|v| expression(&(*v).clone()).ceiling_bytes())
            .sum::<usize>();
    let exact = baseline(&s) + need;
    s.current_memory_limit = Some(exact - 1);
    assert!(matches!(s.admit_same_test_storage(Some(slots),roots),
        Err(EvalError::MemoryConstraintExceeded{limit}) if limit == exact-1));
    s.current_memory_limit = Some(exact);
    s.admit_same_test_storage(Some(slots), roots).unwrap();
    assert_eq!(baseline(&s), exact - need);
    for size in [None, Some(usize::MAX)] {
        assert!(
            matches!(s.admit_same_test_storage(size, roots),Err(EvalError::MemoryConstraintExceeded{limit}) if limit==exact)
        );
    }
}

#[test]
fn same_test_working_charge_nests_survives_vm_refresh_and_unwinds() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    for late in [false, true] {
        let mut s = armed();
        if !late {
            s.current_memory_limit = Some(usize::MAX);
            s.note_accounting_arm();
        }
        let before = session_breakdown(&s).field("engine").ceiling_bytes();
        let panic = catch_unwind(AssertUnwindSafe(|| {
            let _: Result<(), EvalError> = s.with_same_test_storage(Some(12345), |s| {
                if late {
                    s.current_memory_limit = Some(usize::MAX);
                    s.note_accounting_arm();
                }
                let outer = baseline(s);
                assert_eq!(
                    session_breakdown(s).field("engine").ceiling_bytes(),
                    before + 12345
                );
                s.current_memory_limit = Some(outer + 456 - 1);
                let e = s.with_same_test_storage(Some(456), |_| -> Result<(), EvalError> {
                    panic!("entered on refusal")
                });
                assert!(
                    matches!(e,Err(EvalError::MemoryConstraintExceeded{limit}) if limit==outer+455)
                );
                assert_eq!(baseline(s), outer);
                s.current_memory_limit = Some(outer + 456);
                let e = s.with_same_test_storage(Some(456), |s| -> Result<(), EvalError> {
                    assert_eq!(baseline(s), outer + 456);
                    s.set_vm_active_bytes(31);
                    assert_eq!(baseline(s), outer + 456 + 31);
                    s.set_vm_active_bytes(0);
                    Err(EvalError::Cancelled)
                });
                assert!(matches!(e, Err(EvalError::Cancelled)));
                assert_eq!(baseline(s), outer);
                panic!("end native scope");
            });
        }));
        assert_eq!(
            panic.unwrap_err().downcast_ref::<&str>(),
            Some(&"end native scope")
        );
        assert_eq!(s.engine.debug.native_storage_bytes, 0);
        assert_eq!(
            session_breakdown(&s).field("engine").ceiling_bytes(),
            before
        );
        s.assert_maintained_memory_accounting();
    }
}
