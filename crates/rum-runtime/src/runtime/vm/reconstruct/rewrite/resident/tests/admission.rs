use super::*;

#[test]
fn only_nonempty_bounded_integer_lists_take_the_leaf_turns() {
    let _entry = NativeStackEntry::enter();
    for (width, admitted) in [(0, false), (1, true), (4096, true), (4097, false)] {
        let mut s = session();
        let target = Expr::call(system_expr("List"), vec![Expr::small_integer(-7); width]);
        let op = Expr::call(
            system_expr("Replace"),
            vec![
                target.clone(),
                s.lower_text("z->0").unwrap(),
                s.lower_text("{1}").unwrap(),
            ],
        );
        let (value, log) = observed(|| {
            Machine::new(&s, op)
                .unwrap()
                .run_until_input(&mut s)
                .unwrap()
        });
        assert_eq!(value, target);
        assert_eq!(
            log.len(),
            if admitted { 1 + 3 * width } else { 0 },
            "width {width}"
        );
    }
}

#[test]
fn a_late_hit_or_nonliteral_rule_runs_the_original_rewrite() {
    let _entry = NativeStackEntry::enter();
    for (source, expected) in [
        ("Replace[{1,2,z}, z -> 91, {1}]", "{1,2,91}"),
        (
            "Replace[{1,2,12345678901234567890123456789}, z -> 91, {1}]",
            "{1,2,12345678901234567890123456789}",
        ),
        ("Replace[{1,2}, z :> 0, {1}]", "{1,2}"),
        ("Replace[{1,2}, (x_ /; x === 2) :> 8, {1}]", "{1,8}"),
        ("Replace[{1,2}, {z -> 0,2 -> 8}, {1}]", "{1,8}"),
        ("Replace[{1,2}, Null -> 0, {1}]", "{1,2}"),
        ("Replace[{1,2}, z -> {0}, {1}]", "{1,2}"),
        ("Replace[{1,2}, z -> 0, {-1}]", "{1,2}"),
        ("Replace[{1,2}, z -> 0, {1}, Heads -> True]", "{1,2}"),
        ("z=2;Replace[{1,2}, z -> 8, {1}]", "{1,8}"),
        ("Replace[(z=2;{1,2}), z -> 8, {1}]", "{1,8}"),
        ("Block[{z=2},Replace[{1,2}, z -> 8, {1}]]", "{1,8}"),
    ] {
        let mut s = session();
        let (value, log) = observed(|| run(&mut s, source));
        assert_eq!(value, s.lower_text(expected).unwrap(), "{source}");
        assert!(log.is_empty(), "{source}: {log:?}");
    }
}

// Isolate qualification from lowering: an embedding may supply identified
// symbols, or capabilities/handlers may have changed while Options was live.
#[test]
fn qualification_checks_live_dispatch_and_both_forms_of_the_rule() {
    for setting in [
        "canonical",
        "shadow-replace",
        "shadow-rule",
        "shadow-list",
        "id-replace",
        "id-rule",
        "id-list",
        "id-key",
        "delayed",
        "guard",
        "lhs",
        "matcher",
        "rhs",
        "defined",
        "dynamic",
        "removed",
        "stub",
        "key-attrs",
        "replace-attrs",
        "rule-attrs",
        "list-attrs",
        "list-handler",
        "replaced-rule",
        "denied-rule",
        "denied-replace",
    ] {
        let mut s = session();
        let named = |name: &'static str, part| {
            if setting.strip_prefix("id-") == Some(part) {
                Symbol::with_identity(if part == "key" { "Global`" } else { "System`" }, name, 37)
            } else if part == "key" || setting.strip_prefix("shadow-") == Some(part) {
                Symbol::new("Global`", name)
            } else {
                Symbol::system(name)
            }
        };
        let replace = named("Replace", "replace");
        let operator = named("Rule", "rule");
        let list = named("List", "list");
        let z = named("z", "key");
        let key = Expr::Atom(Atom::Symbol(z));
        let rhs = Expr::small_integer(0);
        let target = Expr::call(Expr::Atom(Atom::Symbol(list)), vec![rhs.clone()]);
        let pair = vec![key.clone(), rhs.clone()];
        let mut rules = s
            .compile_rewrite_rules_for_matching(&Expr::call(system_expr("Rule"), pair.clone()))
            .unwrap();
        match setting {
            "delayed" => rules[0].delayed = true,
            "guard" => rules[0].guards = vec![system_expr("True")].into(),
            "lhs" => rules[0].lhs = Expr::symbol("other"),
            "matcher" => rules[0].matcher = MatcherNode::Exact(rhs.clone()),
            "rhs" => rules[0].rhs = Expr::small_integer(1),
            "defined" => s.store_immediate_symbol_own_value(z, rhs.clone()),
            "dynamic" => {
                s.push_dynamic_own_value_binding(z, None);
            }
            "removed" => {
                s.removed_symbols.insert(z);
            }
            "stub" => {
                s.declared_stubs.insert(z);
            }
            "key-attrs" | "replace-attrs" | "rule-attrs" | "list-attrs" => {
                let head = match setting {
                    "key-attrs" => z,
                    "replace-attrs" => replace,
                    "rule-attrs" => operator,
                    _ => list,
                };
                s.set_attribute_set_for_symbol(
                    head,
                    s.attribute_set_for_symbol(&head).with(Attribute::Orderless),
                );
            }
            "list-handler" | "replaced-rule" | "denied-rule" | "denied-replace" => {
                let name = if setting == "denied-replace" {
                    replace
                } else {
                    operator
                };
                let mut spec = s.builtin_dispatch_spec_for_symbol(&name).unwrap();
                if setting == "list-handler" {
                    spec.name = "List";
                }
                if setting.starts_with("denied") {
                    spec.capability = Capability::FileRead;
                }
                if setting.starts_with("denied") {
                    s.register_vm_fixture(spec);
                    s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
                } else {
                    s.register_builtin(spec);
                }
            }
            _ => (),
        }
        let mut r = Rewrite {
            domain: Domain::for_head(&replace),
            source: RuleApplicationSource::Replace,
            rules,
            levels: Some(CasesLevelSpec::exact(1)),
            heads: false,
            limit: usize::MAX,
            plan: scan::Plan::Linear,
            completed: Vec::new(),
        };
        let args = [
            target.clone(),
            Expr::call(Expr::Atom(Atom::Symbol(operator)), pair),
            s.lower_text("{1}").unwrap(),
        ];
        r.qualify_resident(&s, &Program::default(), &target, &args);
        assert_eq!(
            r.admits_resident_leaf(),
            setting == "canonical",
            "{setting}"
        );
    }
}

#[test]
fn an_option_time_rebinding_prevents_admission_without_recompiling_the_rule() {
    let _entry = NativeStackEntry::enter();
    for attr in [true, false] {
        let mut s = session();
        let z = Symbol::new("Global`", "z");
        let (value, log) = observed(|| {
            with_turn_observer(
                Box::new(move |m, s| {
                    if pending(m) == Some((Turn::Root, 0)) {
                        if attr {
                            s.set_attribute_set_for_symbol(
                                z,
                                AttributeSet::from_attribute(Attribute::Orderless),
                            );
                        } else {
                            s.store_immediate_symbol_own_value(z, Expr::small_integer(2));
                        }
                    }
                    Ok(())
                }),
                || run(&mut s, "Replace[{1,2}, z -> 8, {1}]"),
            )
        });
        assert_eq!(
            value,
            s.lower_text("{1,2}").unwrap(),
            "prepared symbol stays frozen"
        );
        assert!(log.is_empty());
    }
}

#[test]
fn a_could_match_leaves_the_unissued_scan_to_the_matcher() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let (value, log) = observed(|| {
        with_turn_observer(
            Box::new(|m, s| {
                if pending(m) == Some((Turn::Reject, 0)) {
                    let Some(Frame::Reconstruct(c)) = m.frames.last_mut() else {
                        panic!("expected cursor")
                    };
                    let r = c.rewrite.as_mut().unwrap();
                    assert!(r.admits_resident_leaf());
                    // Exercise the conservative fall-through independently of qualification.
                    r.rules[0].lhs = Expr::small_integer(1);
                    r.rules[0].matcher = MatcherNode::Exact(Expr::small_integer(1));
                    let slots = (c.work.len(), c.work.capacity(), r.completed.capacity());
                    assert!(!c.resident_leaf_turn(s, &m.program));
                    assert_eq!(
                        slots,
                        (
                            c.work.len(),
                            c.work.capacity(),
                            c.rewrite.as_ref().unwrap().completed.capacity()
                        )
                    );
                    assert!(
                        matches!(c.work.last(),Some(Work::Rewrite(Task::Scan(e,1,0))) if e == &Expr::small_integer(1))
                    );
                }
                Ok(())
            }),
            || run(&mut s, "Replace[{1}, z -> 8, {1}]"),
        )
    });
    assert_eq!(value, s.lower_text("{8}").unwrap());
    assert_eq!(
        log.iter().map(|x| x.0).collect::<Vec<_>>(),
        [Turn::Root, Turn::Visit]
    );
}
