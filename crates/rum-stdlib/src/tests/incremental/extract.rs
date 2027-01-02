//! Only the first fresh installation keeps the kernel's stock Extract.
//! A common high-limit answer alone would not distinguish the two routes.
use super::{BuiltinSpec, Session, installed, unique};
use rum_core::Expr;

mod evidence;
mod standard;

fn check(s: &mut Session, native: bool, blocked: bool) {
    let text = "x".repeat(65536);
    let body = if native {
        format!(r#"SavedFold[Extract,{{"{text}"}},{{{{{{1}},{{1}},{{1}}}}}}]"#)
    } else {
        format!(r#"Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}]"#)
    };
    for limit in [
        Some(if native { 1250000 } else { 850000 }),
        Some(8388608),
        None,
    ] {
        let input = match limit {
            Some(n) => format!("MemoryConstrained[{body},{n},blocked]"),
            None => body.clone(),
        };
        let out = s.eval_request(&input).unwrap();
        assert!(out.messages.is_empty() && out.prints.is_empty() && out.termination.is_none());
        assert!(s.active_memory_limit().is_none());
        if blocked && limit.is_some_and(|n| n < 8388608) {
            assert!(
                out.value == s.lower_text("blocked").unwrap(),
                "missing selected refusal"
            );
        } else {
            let Expr::Call { head, args } = out.value else {
                panic!("unexpected fallback at {limit:?}")
            };
            assert_eq!(head.to_string(), "List");
            assert_eq!(args.len(), 3);
            assert!(args.iter().all(|item| item == &Expr::string(&text)));
        }
    }
}

#[test]
fn first_stdlib_installation_keeps_stock_extract_and_repeats_keep_the_compound_adapter() {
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
            check(&mut s, false, installs == 1);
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
fn installing_after_an_attribute_change_replaces_the_cached_attributes_and_origin() {
    for mut s in [Session::new(), installed()] {
        for (call, expected) in [
            ("Attributes[Extract]", "List[Protected]"),
            ("Unprotect[Extract]", r#"List["Extract"]"#),
            ("SetAttributes[Extract, HoldFirst]", "Null"),
            ("Attributes[Extract]", "List[HoldFirst]"),
        ] {
            let out = s.eval_request(call).unwrap();
            assert_eq!(out.value.to_string(), expected);
            assert!(out.messages.is_empty());
        }
        crate::install_core(&mut s);
        let out = s.eval_request("Attributes[Extract]").unwrap();
        assert_eq!(out.value.to_string(), "List[Protected]");
        assert!(out.messages.is_empty());
        check(&mut s, false, false);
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

#[test]
fn calling_the_stock_function_directly_cannot_borrow_the_outer_build() {
    let mut s = installed();
    let extract = unique(s.registered_builtin_specs())["Extract"];
    s.register_builtin(BuiltinSpec::ordinary(
        "RawExtract",
        "raw",
        |s, _, _| {
            assert_eq!(s.active_memory_limit(), Some(850000));
            let handler = s
                .registered_builtin_specs()
                .find(|spec| spec.name == "Extract")
                .unwrap()
                .handler
                .unwrap();
            // The selected payload alone exceeds the limit. Only a small
            // sentinel crosses the host's own result checkpoint.
            let list = Expr::system_symbol("List");
            let value = Expr::string("x".repeat(65536));
            let source = Expr::call(list.clone(), vec![value.clone()]);
            let path = Expr::call(list.clone(), vec![Expr::small_integer(1)]);
            let paths = Expr::call(list.clone(), vec![path; 16]);
            let args = vec![source, paths].into();
            let result = handler(s, &Expr::system_symbol("Extract"), &args)?;
            assert_eq!(result, Expr::call(list, vec![value; 16]));
            Ok(Expr::small_integer(17))
        },
        extract.memory_growth,
    ));
    let out = s
        .eval_request("MemoryConstrained[RawExtract[],850000,blocked]")
        .unwrap();
    assert_eq!(out.value, Expr::small_integer(17));
    assert!(out.messages.is_empty() && out.prints.is_empty() && out.termination.is_none());
    let shadow = s.accounting_shadow().unwrap().snapshot();
    assert_eq!((shadow.callbacks, shadow.walker_fallbacks), (0, 1));
    check(&mut s, false, true);
}

#[test]
fn a_matching_id_never_overrides_the_supplied_handler_or_its_companion() {
    fn replace(s: &mut Session, paired: bool) {
        let mut spec = unique(s.registered_builtin_specs())["Extract"];
        spec.handler = Some(|s, _, _| {
            Ok(Expr::small_integer(if s.active_memory_limit().is_some() {
                222
            } else {
                111
            }))
        });
        if paired {
            s.register_accounting_builtin(spec, |_, _, _| Ok(Expr::small_integer(333)));
        } else {
            s.register_builtin(spec);
        }
    }
    for attest in [false, true] {
        let mut s = installed();
        for paired in [false, true, false] {
            if attest {
                s.bind_core_vm_builtins(if paired {
                    |s| replace(s, true)
                } else {
                    |s| replace(s, false)
                });
            } else {
                replace(&mut s, paired);
            }
            for (input, marker) in [
                ("Extract[{42},{{1}}]", 111),
                (
                    "MemoryConstrained[Extract[{42},{{1}}],8388608]",
                    if paired { 333 } else { 222 },
                ),
            ] {
                let out = s.eval_request(input).unwrap();
                assert_eq!(out.value, Expr::small_integer(marker));
                assert!(
                    out.messages.is_empty() && out.prints.is_empty() && out.termination.is_none()
                );
            }
        }
    }
}
