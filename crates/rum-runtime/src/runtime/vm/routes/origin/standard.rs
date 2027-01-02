//! Exercise preparation before unit-only fixture registrations. Each dirty
//! input is independent so a generation change cannot mask another veto.
use super::*;
use crate::runtime::{RuntimeInputRequest, vm::bytecode::Stamp};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn fresh(marked: bool) -> Session {
    let mut s = Session::with_config(Default::default());
    assert!(!s.request_admitted);
    s.install_option_reentry_domain(&[]);
    if marked {
        assert!(s.prepare_standard_core());
    }
    origin(&s, marked);
    s
}

#[test]
fn an_admission_moves_with_the_session_and_vetoes_only_future_preparation() {
    for marked in [false, true] {
        let mut used = fresh(marked);
        let mut idle = fresh(marked);
        let before = slot(&used);
        assert_eq!(
            used.eval_request("17").unwrap().value,
            Expr::small_integer(17)
        );
        assert_eq!(used.next_request_generation.get(), 1);
        assert_eq!(slot(&used).generation, before.generation);
        origin(&used, marked);
        std::mem::swap(&mut used, &mut idle);
        assert!(idle.request_admitted);
        veto(&mut idle);
        assert!(!used.request_admitted);
        assert!(used.prepare_standard_core());
        origin(&used, true);
    }
}

#[track_caller]
fn veto(s: &mut Session) {
    let before = slot(s);
    let specs = s.builtins.clone();
    let stamp = Stamp::new(s);
    let epoch = s.evaluation_epoch;
    let domain = s.option_domain_generation();
    assert!(!s.prepare_standard_core());
    assert!(stamp == Stamp::new(s));
    assert_eq!(s.evaluation_epoch, epoch);
    assert_eq!(s.option_domain_generation(), domain);
    assert_eq!(s.builtins, specs);
    assert_eq!(slot(s).generation, before.generation);
    assert_eq!(slot(s).id, before.id);
    assert!(slot(s).grant == before.grant);
    origin(s, before.stock_extract);
}

#[test]
fn control_route_and_user_state_each_veto_preparation_and_reuse() {
    for marked in [false, true] {
        for dirty in [
            |s: &mut Session| s.install_option_reentry_domain(&[]),
            |s: &mut Session| s.queue_input_response("queued"),
            |s: &mut Session| drop(s.accept_cancellable_request().unwrap()),
            |s: &mut Session| s.pending_input_request = Some(RuntimeInputRequest::new("pending")),
            |s: &mut Session| s.restoring_snapshot = true,
            |s: &mut Session| s.abandonment_active = true,
            |s: &mut Session| s.evaluation_depth.restore(1),
            |s: &mut Session| s.match_depth = 1,
            |s: &mut Session| s.current_memory_limit = Some(8388608),
            |s: &mut Session| s.current_time_deadline = Some(std::time::Instant::now()),
            |s: &mut Session| s.evaluation_epoch += 1,
            |s: &mut Session| {
                s.definitions.entry(name()).or_default();
            },
            |s: &mut Session| {
                s.options.entry(name()).or_default();
            },
            |s: &mut Session| {
                s.syntax_information.insert(name(), Expr::small_integer(17));
            },
            |s: &mut Session| {
                s.once_values.insert("held".into(), Expr::small_integer(17));
            },
            |s: &mut Session| {
                s.declared_stubs.insert(name());
            },
            |s: &mut Session| {
                s.removed_symbols.insert(name());
            },
            |s: &mut Session| {
                s.gc_candidate_gensyms.insert(name());
            },
            |s: &mut Session| {
                s.symbol_generations
                    .insert(("System".into(), "Extract".into()), 1);
            },
            |s: &mut Session| {
                s.exception_types.insert("Custom".into(), None);
            },
            |s: &mut Session| {
                s.message_definitions
                    .entry(crate::runtime::model::MessageNameKey {
                        symbol: name(),
                        tag: "custom".into(),
                    })
                    .or_default();
            },
            |s: &mut Session| s.next_generated_symbol_id = 1,
            |s: &mut Session| s.loaded_packages.push("Pkg".into()),
            |s: &mut Session| s.load_stack.push("pkg.rum".into()),
            |s: &mut Session| s.bind_core_vm_builtins(|_| ()),
            |s: &mut Session| {
                s.accounting_route
                    .as_mut()
                    .unwrap()
                    .adapters
                    .push((name(), companion));
            },
            |s: &mut Session| {
                s.accounting_route
                    .as_mut()
                    .unwrap()
                    .option_reentries
                    .push(std::any::TypeId::of::<()>());
            },
        ] {
            let mut s = fresh(marked);
            dirty(&mut s);
            veto(&mut s);
        }
        let mut s = fresh(marked);
        let request = s.accept_cancellable_request().unwrap();
        // Isolate the in-flight control from the request counter.
        s.next_request_generation.set(1);
        veto(&mut s);
        drop(request);
        assert!(s.prepare_standard_core());
    }
}

#[test]
fn preparation_leaves_a_waiting_request_resumable() {
    let mut s = fresh(true);
    let wait = s
        .eval_request("Extract[{InputString[]},{{1}}]")
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    assert!(s.request_admitted);
    veto(&mut s);
    let out = s.resume_eval_request_with_input("reply").unwrap();
    assert_eq!(out.value, s.lower_text(r#"{"reply"}"#).unwrap());
    assert!(out.messages.is_empty());
    assert!(s.request_admitted);
    veto(&mut s);
}

#[test]
fn a_caller_cannot_attest_even_an_exact_catalog_into_stock() {
    fn copy(s: &mut Session, spec: BuiltinSpec) {
        for &item in core_builtin_specs() {
            s.register_builtin(if item.name == "Extract" { spec } else { item });
        }
    }
    let stock_session = fresh(true);
    let installers: [fn(&mut Session); 3] = [
        |s| copy(s, stock()),
        |s| copy(s, replacement()),
        |s| copy(s, overlay()),
    ];
    for (case, install) in installers.into_iter().enumerate() {
        let mut s = fresh(false);
        s.bind_core_vm_builtins(install);
        assert_eq!(s.builtins.len(), 185);
        assert_eq!(s.evaluation_epoch, stock_session.evaluation_epoch);
        assert_eq!(s.engine.generation(), stock_session.engine.generation());
        assert_eq!(slot(&s).generation, slot(&stock_session).generation);
        assert_eq!(slot(&s).id, slot(&stock_session).id);
        assert!(slot(&s).grant == Grant::Catalog);
        if case == 0 {
            assert_eq!(s.builtins, stock_session.builtins);
        }
        origin(&s, false);
        veto(&mut s);
    }
}

#[test]
fn outer_binders_and_swaps_cannot_lend_or_restore_origin() {
    let mut s = fresh(false);
    s.bind_core_vm_builtins(|s| {
        assert!(s.prepare_standard_core());
        origin(s, true);
    });
    origin(&s, false);
    veto(&mut s);
    let mut clean = fresh(false);
    clean.bind_core_vm_builtins(|s| {
        assert!(s.prepare_standard_core());
        let mut dirty = fresh(false);
        dirty.register_builtin(replacement());
        std::mem::swap(s, &mut dirty);
        origin(&dirty, true);
        assert!(dirty.prepare_standard_core());
        origin(s, false);
    });
    origin(&clean, false);
    veto(&mut clean);
    assert_eq!(
        clean.builtin_dispatch_spec_for_symbol(&name()),
        Some(replacement())
    );
    let mut dirty = fresh(true);
    std::mem::swap(&mut clean, &mut dirty);
    origin(&clean, true);
    origin(&dirty, false);
}

#[test]
fn interrupted_catalog_and_tail_writes_cannot_mint_or_rearm() {
    let mut s = fresh(false);
    let err = catch_unwind(AssertUnwindSafe(|| {
        s.bind_core_vm_builtins(|s| {
            for &spec in core_builtin_specs() {
                s.register_builtin(spec);
            }
            panic!("before attestation");
        })
    }))
    .unwrap_err();
    assert_eq!(err.downcast_ref::<&str>(), Some(&"before attestation"));
    origin(&s, false);
    veto(&mut s);
    fn tail(s: &mut Session, name: &'static str) {
        s.register_builtin(BuiltinSpec {
            name,
            ..replacement()
        });
        panic!("tail");
    }
    for rewrite in [false, true] {
        let mut s = fresh(true);
        let err = catch_unwind(AssertUnwindSafe(|| {
            s.bind_core_vm_builtins(if rewrite {
                |s| tail(s, "Extract")
            } else {
                |s| tail(s, "Tail")
            })
        }))
        .unwrap_err();
        assert_eq!(err.downcast_ref::<&str>(), Some(&"tail"));
        origin(&s, !rewrite);
        veto(&mut s);
        s.install_option_reentry_domain(&[]);
        veto(&mut s);
    }
}

#[test]
fn reuse_does_not_expire_a_head_but_driver_and_binding_writes_do() {
    let mut s = fresh(false);
    let absent = Stamp::new(&s);
    assert!(s.prepare_standard_core());
    assert!(absent.check_binding(&s, &name()).is_err());
    let at = Stamp::new(&s);
    assert!(s.prepare_standard_core());
    assert!(Stamp::new(&s) == at);
    let table = Symbol::system("Table");
    s.bind_core_vm_builtins(|s| {
        s.register_builtin(BuiltinSpec {
            name: "Table",
            ..stock()
        });
    });
    let tail = Stamp::new(&s);
    s.engine
        .debug
        .bindings
        .installed_driver(DriverKind::Iterator);
    assert!(tail.check_binding(&s, &table).is_err());
    at.check_binding(&s, &name()).unwrap();
    origin(&s, true);
    s.bind_core_vm_builtins(|s| s.register_builtin(stock()));
    assert!(at.check_binding(&s, &name()).is_err());
    origin(&s, false);
}

#[test]
fn interned_id_can_reject_but_cannot_establish_identity_or_origin() {
    let mut s = fresh(true);
    let generated = Symbol::with_identity(name().context(), "Extract", 17);
    assert_eq!(generated.interned_id(), name().interned_id());
    assert!(s.matches_stock_extract(&generated));
    assert!(!s.vm_catalog_builtin_is_canonical(generated));
    for other in [
        Symbol::from_name("Extract"),
        Symbol::system("ByteCount"),
        Symbol::system("Context"),
    ] {
        assert!(!s.matches_stock_extract(&other));
    }
    s.bind_core_vm_builtins(|s| s.register_builtin(stock()));
    assert!(s.vm_catalog_builtin_is_canonical(name()));
    assert!(!s.matches_stock_extract(&name()));
    assert!(!s.matches_stock_extract(&generated));
}
