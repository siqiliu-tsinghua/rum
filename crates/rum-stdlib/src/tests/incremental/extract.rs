//! The installed library replaces the kernel's stock Extract registration.
//! A common high-limit answer alone would not distinguish the two routes.
use super::{BuiltinSpec, Session, installed, unique};
use rum_core::Expr;

mod evidence;

fn check(s: &mut Session, native: bool, blocked: bool) {
    let text = "x".repeat(65536);
    let body = if native {
        format!(r#"SavedFold[Extract,{{"{text}"}},{{{{{{1}},{{1}},{{1}}}}}}]"#)
    } else {
        format!(r#"Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}]"#)
    };
    for limit in [if native { 1250000 } else { 850000 }, 8388608] {
        let input = format!("MemoryConstrained[{body},{limit},blocked]");
        let out = s.eval_request(&input).unwrap();
        assert!(out.messages.is_empty());
        assert!(s.active_memory_limit().is_none());
        if blocked && limit < 8388608 {
            assert!(
                out.value == s.lower_text("blocked").unwrap(),
                "missing selected refusal"
            );
        } else {
            let Expr::Call { args, .. } = out.value else {
                panic!("unexpected fallback at {limit}")
            };
            assert_eq!(args.len(), 3);
            assert!(args.iter().all(|item| item == &Expr::string(&text)));
        }
    }
}

#[test]
fn repeated_stdlib_installation_keeps_legacy_extract_and_the_compound_adapter() {
    check(&mut Session::new(), false, true);
    for configured in [false, true] {
        for installs in [1, 2] {
            let mut s = if configured {
                Session::with_config(Default::default())
            } else {
                Session::new()
            };
            for _ in 0..installs {
                crate::install_core(&mut s);
            }
            assert!(s.accounting_shadow().is_none());
            check(&mut s, false, false);
            let shadow = s.accounting_shadow().unwrap();
            let first = shadow.snapshot();
            assert_eq!((first.callbacks, first.walker_fallbacks), (0, 2));
            let out = s
                .eval_request(
                    "MemoryConstrained[CompoundExpression[1,Extract[{42},{{1}}]],8388608,blocked]",
                )
                .unwrap();
            assert_eq!(out.value, s.lower_text("{42}").unwrap());
            let second = shadow.snapshot();
            assert_eq!((second.callbacks, second.walker_fallbacks), (1, 3));
            assert_eq!(second.pushes, second.pops);
        }
    }
}

#[test]
fn an_installed_native_fold_reenters_fresh_build_with_the_current_origin() {
    // Save the actual native handler, leaving the target Extract untouched.
    let original = unique(installed().registered_builtin_specs())["Fold"];
    for stock in [true, false] {
        let mut s = Session::new();
        s.register_builtin(BuiltinSpec::ordinary(
            "SavedFold",
            "saved",
            original.handler.unwrap(),
            original.memory_growth,
        ));
        if !stock {
            s.bind_core_vm_builtins(|s| {
                s.register_builtin(unique(s.registered_builtin_specs())["Extract"])
            });
        }
        check(&mut s, true, stock);
    }
}
