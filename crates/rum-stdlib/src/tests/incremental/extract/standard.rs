//! Public installation paths, using the same VM, limits and expression on
//! both sides of each pair. A reattested stock handler is the legacy control.
use super::*;
use rum_runtime::{
    BuiltinRegistrations, Capability, CapabilityPolicy, SessionConfig, SessionRequestError,
};

fn configured() -> Session {
    Session::with_config(SessionConfig::default())
}

fn unrelated(s: &mut Session) {
    let spec = unique(rum_runtime::core_builtin_specs().iter())["Extract"];
    s.register_builtin(BuiltinSpec {
        name: "OtherHead",
        ..spec
    });
}

fn reattest(s: &mut Session) {
    s.bind_core_vm_builtins(|s| {
        s.register_builtin(unique(s.registered_builtin_specs())["Extract"]);
    });
}

fn catalog(s: &mut Session) {
    let mut expected = unique(rum_runtime::core_builtin_specs().iter());
    let tail = unique(crate::tests::stdlib_catalog_specs());
    assert_eq!(
        tail.keys()
            .filter(|name| expected.contains_key(**name))
            .count(),
        18
    );
    assert!(!tail.contains_key("Extract"));
    expected.extend(tail);
    assert_eq!(
        expected.len(),
        if cfg!(feature = "hash") { 643 } else { 637 }
    );
    super::super::check_installation(&expected, &unique(s.registered_builtin_specs()));
    assert_eq!(s.registered_option_reentry_ids().len(), 1);
    assert_eq!(s.certified_option_reentry_domain().len(), 1);
    for &(name, value) in crate::character_classes::CHARACTER_CLASS_CONSTANTS {
        assert_eq!(s.eval_request(name).unwrap().value, Expr::string(value));
    }
    for (call, expected) in [
        ("Default[Plus]", "0"),
        ("Default[Times]", "1"),
        ("Fold[Plus,0,{1,2}]", "3"),
        ("ArrayQ[{1,2}]", "True"),
        ("Table[k,{k,2}]", "List[1, 2]"),
        ("Map[Identity,{1}]", "List[1]"),
        ("Keys[<|a->2|>]", "List[a]"),
    ] {
        let out = s.eval_request(call).unwrap();
        assert_eq!(out.value.to_string(), expected, "{call}");
        assert!(out.messages.is_empty());
    }
}

#[test]
fn first_install_on_each_constructor_preserves_all_winners_and_the_stock_route() {
    for mut s in [
        Session::default(),
        Session::new(),
        Session::new_suspension_vm(),
        configured(),
        Session::suspension_vm_with_config(Default::default()),
    ] {
        crate::install_core(&mut s);
        check(&mut s, false, true);
        catalog(&mut s);
        crate::install_core(&mut s);
        check(&mut s, false, false);
        catalog(&mut s);
    }
}

#[test]
fn configuration_is_not_a_guest_or_a_binding_write() {
    let mut config = SessionConfig::default()
        .with_capability_policy(CapabilityPolicy::allow([]))
        .with_current_context("Study")
        .with_context_path(["Study"])
        .with_package_search_paths(["one", "two"])
        .with_tracing(true)
        .with_asserts_enabled(true)
        .normalized();
    config.resource_limits.eval_memory_limit = Some(8388608);
    for mut s in [
        Session::with_config(config.clone()),
        Session::suspension_vm_with_config(config.clone()),
    ] {
        crate::install_core(&mut s);
        assert_eq!(s.configuration(), config);
        s.enable_tracing(false);
        s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
        let text = "x".repeat(65536);
        let call = format!(
            r#"System`MemoryConstrained[System`Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}],850000,blocked]"#
        );
        let out = s.eval_request(&call).unwrap();
        assert_eq!(out.value, s.lower_text("blocked").unwrap());
        assert!(out.messages.is_empty());
        s.apply_config(Default::default());
        check(&mut s, false, true);
    }
}

#[test]
fn a_dirty_first_install_and_a_clean_install_with_the_same_tail_are_distinct() {
    let dirty: [fn(&mut Session); 6] = [
        unrelated,
        |s| s.bind_core_vm_builtins(|_| ()),
        |s| s.install_option_reentry_domain(crate::option_domain::DECLARATION),
        |s| s.install_vm_feedback_driver(crate::functional_ops::feedback::advance),
        |s| drop(s.accept_cancellable_request().unwrap()),
        |s| s.queue_input_response("queued"),
    ];
    for write in dirty {
        for new in [configured, Session::new] {
            for before in [false, true] {
                let mut s = new();
                if before {
                    write(&mut s);
                }
                crate::install_core(&mut s);
                if !before {
                    write(&mut s);
                }
                check(&mut s, false, !before);
            }
        }
    }
}

#[test]
fn request_admission_prevents_first_install_fast_path_even_without_user_state() {
    let admitted: [fn(&mut Session); 7] = [
        |s| {
            s.eval_request("17").unwrap();
        },
        |s| {
            s.eval_expr_request(Expr::small_integer(17)).unwrap();
        },
        |s| {
            s.eval_script_request("17").unwrap();
        },
        |s| {
            s.eval_ordered_request("17").into_outcome().unwrap();
        },
        |s| {
            s.restore_snapshot_request("17").unwrap();
        },
        |s| {
            assert!(matches!(
                s.eval_request("f[").unwrap_err().error,
                SessionRequestError::Syntax(_)
            ));
        },
        |s| {
            let ticket = s.accept_cancellable_request().unwrap();
            s.eval_accepted_request(ticket, "17").unwrap();
        },
    ];
    for constructor in [configured, Session::new] {
        for request in admitted {
            let mut s = constructor();
            request(&mut s);
            crate::install_core(&mut s);
            check(&mut s, false, false);
        }
        let mut raw = constructor();
        raw.lower_request("17").unwrap();
        raw.eval_text("17").unwrap();
        crate::install_core(&mut raw);
        check(&mut raw, false, true);
    }
}

#[test]
fn requests_keep_kernel_origin_until_the_first_standard_rewrite() {
    for input in ["InputString[]", "sentinel=17"] {
        let mut s = Session::new();
        if input == "InputString[]" {
            assert!(matches!(
                s.eval_request(input).unwrap_err().error,
                SessionRequestError::InputRequired { .. }
            ));
            assert_eq!(
                s.resume_eval_request_with_input("reply").unwrap().value,
                Expr::string("reply")
            );
        } else {
            assert_eq!(
                s.eval_request(input).unwrap().value,
                Expr::small_integer(17)
            );
        }
        check(&mut s, false, true);
        crate::install_core(&mut s);
        check(&mut s, false, false);
        if input == "sentinel=17" {
            assert_eq!(
                s.eval_request("sentinel").unwrap().value,
                Expr::small_integer(17)
            );
        }
    }
}

#[test]
fn capture_and_text_are_observational_but_apply_and_binary_import_retire_origin() {
    let mut source = installed();
    source.restore_snapshot_request("kept=17;").unwrap();
    let image = source.encode_binary_snapshot().unwrap();
    for automatic in [false, true] {
        let replay = BuiltinRegistrations::capture(&source, automatic);
        check(&mut source, false, true);
        let mut stage = if automatic { installed() } else { configured() };
        replay.apply(&mut stage).unwrap();
        check(&mut stage, false, false);
        stage.eval_snapshot_restore_request("kept=19;").unwrap();
        check(&mut stage, false, false);
    }
    let mut stage = installed().import_binary_snapshot(&image).unwrap();
    assert_eq!(
        stage.eval_request("kept").unwrap().value,
        Expr::small_integer(17)
    );
    check(&mut stage, false, false);
    let empty = configured().encode_binary_snapshot().unwrap();
    let mut imported = configured().import_binary_snapshot(&empty).unwrap();
    crate::install_core(&mut imported);
    check(&mut imported, false, false);
}

#[test]
fn reinstall_expires_a_suspended_extract_while_unrelated_writes_do_not() {
    let unrelated: fn(&mut Session) = unrelated;
    for (write, stale) in [
        (unrelated, None),
        (reattest, Some("Extract")),
        (crate::install_core, Some("MemoryConstrained")),
    ] {
        let mut s = installed();
        let parked =
            s.eval_request("MemoryConstrained[Extract[{InputString[]},{{1}}],8388608,blocked]");
        assert!(matches!(
            parked.unwrap_err().error,
            SessionRequestError::InputRequired { .. }
        ));
        write(&mut s);
        let result = s.resume_eval_request_with_input("reply");
        if let Some(head) = stale {
            assert!(
                matches!(result.unwrap_err().error, SessionRequestError::Other { message }
                if message == format!("suspension VM: stale VM binding for {head}"))
            );
        } else {
            let out = result.unwrap();
            assert_eq!(out.value, s.lower_text(r#"{"reply"}"#).unwrap());
            assert!(out.messages.is_empty());
        }
        assert!(s.active_memory_limit().is_none());
        check(&mut s, false, stale.is_none());
    }
}

#[test]
fn option_replacement_and_full_reinstallation_expire_different_resume_checks() {
    let call =
        r#"StringReplace["A", "a" -> "b", IgnoreCase :> SameQ[InputString["case: "], "yes"]]"#;
    for reinstall in [false, true] {
        let mut s = configured();
        crate::install_core(&mut s);
        let wait = s.eval_request(call).unwrap_err();
        assert!(
            matches!(wait.error, SessionRequestError::InputRequired { request }
            if request.prompt == "case: ")
        );
        if reinstall {
            crate::install_core(&mut s);
            let stale = s.resume_eval_request_with_input("yes").unwrap_err();
            assert!(matches!(stale.error, SessionRequestError::Other { message }
                if message == "suspension VM: stale VM binding for StringReplace"));
        } else {
            s.install_option_reentry_domain(crate::option_domain::DECLARATION);
            let out = s.resume_eval_request_with_input("yes").unwrap();
            assert_eq!(out.value, Expr::system_symbol("$Failed"));
            let [m] = &out.messages[..] else {
                panic!("option generation did not expire")
            };
            assert_eq!(
                (m.symbol.as_str(), m.tag.as_str(), m.text.as_str()),
                (
                    "General",
                    "optreentry",
                    "The option reentry domain changed during suspension."
                )
            );
        }
        check(&mut s, false, !reinstall);
    }
}

#[test]
fn installed_shape_misses_and_diagnostics_match_the_supplied_handler() {
    let misses = include_str!(
        "../../../../../rum-runtime/src/runtime/vm/oracle/growth/tests/production/extract-misses.rum"
    );
    assert_eq!(misses.lines().count(), 26);
    let mut s = configured();
    crate::install_core(&mut s);
    let mut legacy = installed();
    reattest(&mut legacy);
    check(&mut s, false, true);
    check(&mut legacy, false, false);
    for body in misses
        .lines()
        .chain(["Extract[{42},{}]", "Extract[{42},{{1},{1}}]"])
    {
        let input = format!("MemoryConstrained[{body},8388608,blocked]");
        let actual = s.eval_request(&input).unwrap();
        assert_eq!(actual, legacy.eval_request(&input).unwrap(), "{body}");
    }
    for paths in [
        "{{2},{3},{1}}",
        "{{1},{2},{3}}",
        "{{1},{1},{2}}",
        "{{2},{1,1}}",
    ] {
        let body = format!("Extract[{{42}},{paths}]");
        let input = format!("MemoryConstrained[{body},8388608,blocked]");
        let out = s.eval_request(&input).unwrap();
        assert_eq!(out, legacy.eval_request(&input).unwrap());
        assert_eq!(out.value, s.lower_text(&body).unwrap());
        assert_eq!(out.messages.len(), 2);
        for m in out.messages {
            assert_eq!(
                (m.symbol.as_str(), m.tag.as_str(), m.text.as_str()),
                ("Extract", "partw", "Part 2 of List[42] does not exist.")
            );
        }
    }
}
