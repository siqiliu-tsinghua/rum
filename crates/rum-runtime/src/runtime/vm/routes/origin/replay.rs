//! Inspect origin directly. A successful replay can be indistinguishable by value.
use super::*;

fn bare() -> Session {
    Session::with_config(Default::default())
}

#[test]
fn empty_replay_retires_origin_even_on_error() {
    for automatic in [false, true] {
        let mut source = bare();
        for fails in [false, true] {
            if fails {
                // A missing installed value makes capture retain an error.
                source.installed_system_own_values.insert(name());
            }
            let replay = BuiltinRegistrations::capture(&source, automatic);
            for mut stage in [Session::new(), bare()] {
                origin(&stage, stage.builtins.contains_key(&name()));
                let before = slot(&stage);
                let result = replay.apply(&mut stage);
                assert_eq!(
                    result,
                    if fails {
                        Err("invalid installed own value")
                    } else {
                        Ok(())
                    }
                );
                origin(&stage, false);
                assert_eq!(slot(&stage).generation, before.generation);
                assert!(slot(&stage).grant == before.grant);
            }
        }
    }
}

#[test]
fn capture_preserves_the_source_and_never_lends_origin_to_the_target() {
    for automatic in [false, true] {
        let source = Session::new();
        origin(&source, true);
        let replay = BuiltinRegistrations::capture(&source, automatic);
        origin(&source, true);
        for mut stage in [Session::new(), bare()] {
            let expected = !automatic || stage.has_stock_extract();
            replay.apply(&mut stage).unwrap();
            origin(&stage, false);
            assert_eq!(stage.vm_catalog_builtin_is_canonical(name()), expected);
            origin(&source, true);
        }
        for spec in [stock(), overlay(), replacement()] {
            let mut source = Session::new();
            source.register_builtin(spec);
            let expected = slot(&source).grant;
            let replay = BuiltinRegistrations::capture(&source, automatic);
            for mut stage in [Session::new(), bare()] {
                replay.apply(&mut stage).unwrap();
                origin(&stage, false);
                assert!(slot(&stage).grant == expected);
                assert_eq!(
                    stage.builtin_dispatch_spec_for_symbol(&name()),
                    source.builtin_dispatch_spec_for_symbol(&name())
                );
            }
        }
    }
}

#[test]
fn unrelated_or_adapter_only_replay_clears_without_an_extract_write() {
    for adapter in [false, true] {
        let mut source = bare();
        if adapter {
            source.bind_core_vm_builtins(|s| s.register_accounting_builtin(stock(), companion));
        } else {
            source.register_builtin(BuiltinSpec {
                name: "AnotherName",
                ..replacement()
            });
        }
        let replay = BuiltinRegistrations::capture(&source, true);
        for mut stage in [Session::default(), bare()] {
            let before = slot(&stage);
            replay.apply(&mut stage).unwrap();
            origin(&stage, false);
            assert_eq!(slot(&stage).generation, before.generation);
            if adapter {
                assert_eq!(
                    stage.accounting_route.as_ref().unwrap().adapters[0].0,
                    name()
                );
                if before.generation != 0 {
                    let input = "MemoryConstrained[Extract[{42},{{1}}],8388608]";
                    assert_eq!(
                        stage.eval_request(input).unwrap().value,
                        Expr::small_integer(333)
                    );
                }
            } else {
                assert!(stage.builtins.contains_key(&Symbol::system("AnotherName")));
            }
        }
    }
}

#[test]
fn direct_binary_import_clears_without_registration_replay() {
    let mut source = Session::new();
    let image = source.encode_binary_snapshot().unwrap();
    origin(&source, true);
    source.register_vm_fixture(stock());
    origin(&source, false);
    assert_eq!(source.encode_binary_snapshot().unwrap(), image);
    for replay in [false, true] {
        let mut installed = bare();
        installed.register_vm_fixture(stock());
        for mut stage in [Session::new(), bare(), installed] {
            if replay {
                BuiltinRegistrations::capture(&source, false)
                    .apply(&mut stage)
                    .unwrap();
            }
            let before = slot(&stage);
            let imported = stage.import_binary_snapshot(&image).unwrap();
            origin(&imported, false);
            assert_eq!(slot(&imported).generation, before.generation);
            assert!(slot(&imported).grant == before.grant);
        }
    }
    assert!(Session::new().import_binary_snapshot(b"broken").is_err());
}

#[test]
fn text_restore_does_not_rewrite_or_recreate_origin() {
    for initial in [true, false] {
        let mut s = Session::new();
        if !initial {
            s.register_vm_fixture(stock());
        }
        origin(&s, initial);
        s.eval_snapshot_restore_request("x = 17;").unwrap();
        origin(&s, initial);
        s.restore_snapshot_request("y = 42;").unwrap();
        origin(&s, initial);
    }
}
