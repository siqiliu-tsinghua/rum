//! Provenance is independent of generation, authorization and pointer identity.
use super::*;
use crate::runtime::{
    BuiltinFn, Capability, EvalError, Expr, MemoryGrowthContract, SessionConfig,
    SessionRequestError, accounting_mode::AccountingContext, core_builtin_specs,
};
use rum_core::SharedArgs;

mod replay;
mod standard;
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
mod storage;

fn name() -> Symbol {
    Symbol::system("Extract")
}

fn stock() -> BuiltinSpec {
    *core_builtin_specs()
        .iter()
        .find(|s| s.name == "Extract")
        .unwrap()
}

fn replacement() -> BuiltinSpec {
    BuiltinSpec {
        handler: Some(|_, _, _| Ok(Expr::small_integer(222))),
        ..stock()
    }
}

fn companion(_: &mut AccountingContext<'_>, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    Ok(Expr::small_integer(333))
}

fn overlay() -> BuiltinSpec {
    BuiltinSpec::new("Extract", "metadata", MemoryGrowthContract::Incremental)
}

fn slot(s: &Session) -> Binding {
    s.engine.debug.bindings.slots[EXTRACT_SLOT]
}

fn origin(s: &Session, marked: bool) {
    assert_eq!(slot(s).stock_extract, marked, "Extract slot origin");
    assert_eq!(s.has_stock_extract(), marked, "live reader");
    assert_eq!(
        s.engine
            .debug
            .bindings
            .slots
            .iter()
            .filter(|b| b.stock_extract)
            .count(),
        usize::from(marked)
    );
}

#[test]
fn stock_slot_agrees_with_the_catalog_handler_and_native_build_descriptor() {
    assert_eq!(core_builtin_specs().len(), 185);
    let matching: Vec<_> = core_builtin_specs()
        .iter()
        .filter(|s| s.name == "Extract")
        .collect();
    assert_eq!(matching.len(), 1);
    let handler = Session::eval_extract as BuiltinFn;
    let handlers: Vec<_> = core_builtin_specs()
        .iter()
        .filter(|s| s.handler.is_some_and(|f| std::ptr::fn_addr_eq(f, handler)))
        .collect();
    assert_eq!(handlers, matching);
    assert_eq!(stock().dispatch, BuiltinDispatch::Ordinary);
    assert_eq!(stock().capability, Capability::Pure);
    assert_eq!(stock().memory_growth, MemoryGrowthContract::Incremental);
    let index = Index::new(GROUPS);
    let slots: Vec<_> = index
        .dense
        .iter()
        .flatten()
        .chain(index.sparse.values())
        .filter(|d| d.slot == EXTRACT_SLOT)
        .collect();
    assert_eq!(slots.len(), 1);
    let descriptor = descriptor(&name()).unwrap();
    assert_eq!(descriptor.slot, EXTRACT_SLOT);
    assert_eq!(descriptor.owner, Owner::Native);
    assert!(descriptor.build && descriptor.issue.is_none() && descriptor.opcode.is_none());
    assert_eq!(size_of::<crate::runtime::vm::guest::BuildProof>(), 0);
    assert_eq!(
        size_of::<crate::runtime::session::session_state::StockCore>(),
        0
    );
    assert_eq!(
        size_of::<crate::runtime::accounting_mode::ExtractSelection>(),
        0
    );
}

#[test]
fn preparation_requires_a_fresh_domain_and_reuses_only_untouched_stock() {
    let mut s = Session::with_config(Default::default());
    assert!(!s.prepare_standard_core());
    assert!(s.builtins.is_empty() && s.vm_bindings_vacant());
    s.install_option_reentry_domain(&[]);
    assert!(s.prepare_standard_core());
    origin(&s, true);
    let stamp = slot(&s).generation;
    assert_eq!(s.builtins.len(), core_builtin_specs().len());
    assert!(s.prepare_standard_core());
    assert_eq!(s.engine.generation(), stamp);
    s.bind_core_vm_builtins(|_| {});
    assert!(!s.prepare_standard_core());
    origin(&s, true);
    s.bind_core_vm_builtins(|s| s.register_builtin(replacement()));
    let before = s.engine.generation();
    assert!(!s.prepare_standard_core());
    assert_eq!(s.engine.generation(), before);
    origin(&s, false);
    assert_eq!(
        s.builtin_dispatch_spec_for_symbol(&name()),
        Some(replacement())
    );

    for dirty in [
        |s: &mut Session| s.install_option_reentry_domain(&[]),
        |s: &mut Session| s.queue_input_response("waiting"),
        |s: &mut Session| drop(s.accept_cancellable_request().unwrap()),
        |s: &mut Session| s.bind_core_vm_builtins(|_| {}),
    ] {
        let mut s = Session::suspension_vm_with_config(Default::default());
        dirty(&mut s);
        s.install_option_reentry_domain(&[]);
        assert!(!s.prepare_standard_core());
        assert!(s.builtins.is_empty());
        origin(&s, false);
    }
}

#[test]
fn only_the_private_initial_install_marks_the_slot() {
    for mut s in [
        Session::new(),
        Session::default(),
        Session::new_suspension_vm(),
    ] {
        origin(&s, true);
        let before = slot(&s);
        assert_eq!(before.id, name().interned_id());
        assert!(before.grant == Grant::Catalog);
        assert_eq!(s.builtin_dispatch_spec_for_symbol(&name()), Some(stock()));
        assert!(s.vm_catalog_builtin_is_canonical(name()));
        assert!(s.accounting_route.is_none());
        let mut config = s.configuration();
        config.asserts_enabled = !config.asserts_enabled;
        s.apply_config(config);
        s.bind_core_vm_builtins(|s| s.bind_core_vm_builtins(|_| {}));
        s.register_builtin(BuiltinSpec {
            name: "ExtractAlias",
            ..stock()
        });
        s.register_vm_fixture(BuiltinSpec {
            name: "LeafCount",
            ..stock()
        });
        origin(&s, true);
        assert_eq!(slot(&s).generation, before.generation);
        assert!(s.accounting_route.is_none());
        let mut moved = Session::with_config(SessionConfig::default());
        std::mem::swap(&mut s, &mut moved);
        origin(&moved, true);
        origin(&s, false);
        moved.register_builtin(stock());
        origin(&moved, false);
        origin(&Session::new(), true);
    }
    for mut s in [
        Session::empty(),
        Session::with_config(Default::default()),
        Session::suspension_vm_with_config(Default::default()),
    ] {
        origin(&s, false);
        assert_eq!(s.registered_builtin_specs().count(), 0);
        s.bind_core_vm_builtins(|s| {
            for spec in core_builtin_specs() {
                s.register_builtin(*spec);
            }
        });
        assert!(s.vm_catalog_builtin_is_canonical(name()));
        origin(&s, false);
    }
}

fn warm(warmed: bool) -> Session {
    let mut s = Session::new();
    if warmed {
        assert_eq!(
            s.cached_builtin_dispatch_spec_for_symbol(&name()),
            Some(stock())
        );
        assert_eq!(
            s.eval_request("Extract[{42},{{1}}]")
                .unwrap()
                .value
                .to_string(),
            "List[42]"
        );
    }
    origin(&s, true);
    s
}

#[test]
fn every_write_withdraws_before_merge_and_preserves_the_grant_rules() {
    for warmed in [false, true] {
        for (spec, grant) in [
            (stock(), Grant::Withdrawn),
            (
                BuiltinSpec {
                    summary: "copy",
                    ..stock()
                },
                Grant::Extension,
            ),
            (replacement(), Grant::Extension),
            (overlay(), Grant::Inherited),
        ] {
            let mut s = warm(warmed);
            let expected = s.engine.generation() + 1;
            s.register_builtin(spec);
            origin(&s, false);
            assert_eq!(slot(&s).generation, expected);
            assert!(slot(&s).grant == grant);
            assert!(!s.vm_catalog_builtin_is_canonical(name()));
            let merged = s.cached_builtin_dispatch_spec_for_symbol(&name()).unwrap();
            assert!(merged.handler.is_some());
            assert_eq!(merged.summary, spec.summary);
            if grant == Grant::Withdrawn {
                for input in [
                    "Extract[{42},{{1}}]",
                    "MemoryConstrained[Extract[{42},{{1}}],8388608]",
                ] {
                    let failure = s.eval_request(input).unwrap_err();
                    assert!(
                        matches!(failure.error, SessionRequestError::Other { message }
                        if message == "suspension VM: unsupported handler or attributes for Extract")
                    );
                }
            }
            let mut s = warm(warmed);
            let since = s.engine.generation();
            s.register_builtin(spec);
            origin(&s, false);
            s.bind_vm_catalog(since);
            origin(&s, false);
            let inherited = grant == Grant::Inherited;
            assert!(
                slot(&s).grant
                    == if inherited {
                        Grant::Inherited
                    } else {
                        Grant::Catalog
                    }
            );
            assert_eq!(slot(&s).generation, since + if inherited { 1 } else { 2 });
            assert_eq!(s.vm_catalog_builtin_is_canonical(name()), !inherited);
        }
        let mut s = warm(warmed);
        s.register_vm_fixture(stock());
        origin(&s, false);
        assert!(slot(&s).grant == Grant::Catalog);
    }
}

#[test]
fn writes_clear_even_before_the_installer_or_merge_finishes() {
    for install in [stock(), replacement()] {
        let mut s = warm(true);
        let old = s.engine.generation();
        // Stop exactly between withdraw and the fallback/insert in register_builtin.
        assert_eq!(s.registering_builtin(&install), name());
        origin(&s, false);
        assert_eq!(slot(&s).generation, old + 1);
        assert_eq!(s.builtin_dispatch_spec_for_symbol(&name()), Some(stock()));
    }
    let mut s = warm(true);
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        s.bind_core_vm_builtins(|s| {
            s.register_builtin(stock());
            origin(s, false);
            panic!("interrupted installer")
        })
    }))
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"interrupted installer"));
    origin(&s, false);
    assert!(slot(&s).grant == Grant::Withdrawn);
    // Exercise an attestation that rewrites an already marked slot by itself.
    let mut s = Session::default();
    origin(&s, true);
    let earlier = slot(&s).generation - 1;
    s.bind_vm_catalog(earlier);
    origin(&s, false);
    assert!(s.vm_catalog_builtin_is_canonical(name()));
}

#[test]
fn installing_a_companion_clears_first_and_plain_replacement_unpairs() {
    for spec in [stock(), replacement()] {
        let mut s = warm(true);
        let since = s.engine.generation();
        s.register_accounting_builtin(spec, companion);
        origin(&s, false);
        assert_eq!(slot(&s).generation, since + 1);
        assert_eq!(s.accounting_route.as_ref().unwrap().adapters.len(), 1);
        s.bind_vm_catalog(since);
        origin(&s, false);
        let input = "MemoryConstrained[Extract[{42},{{1}}],8388608]";
        assert_eq!(
            s.eval_request(input).unwrap().value,
            Expr::small_integer(333)
        );
        let shadow = s.accounting_shadow().unwrap().snapshot();
        assert_eq!((shadow.callbacks, shadow.walker_fallbacks), (1, 0));
        s.register_vm_fixture(replacement());
        origin(&s, false);
        assert!(s.accounting_route.as_ref().unwrap().adapters.is_empty());
        assert_eq!(
            s.eval_request(input).unwrap().value,
            Expr::small_integer(222)
        );
    }
}
