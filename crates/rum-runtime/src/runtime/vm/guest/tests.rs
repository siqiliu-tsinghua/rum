mod system_heads {
    use super::super::*;
    use rum_core::SYSTEM_CONTEXT;

    fn plus_args() -> Vec<Expr> {
        let nested = Expr::call(
            system_expr("Plus"),
            vec![Expr::integer(2_i64.into()), Expr::integer(3_i64.into())],
        );
        vec![Expr::integer(1_i64.into()), nested]
    }

    #[test]
    fn identity_free_system_head_skips_the_text_lookup() {
        let mut session = Session::new();
        reset_text_head_lookups();
        let normalized = dispatch_arguments(
            &mut session,
            Symbol::system("Plus"),
            plus_args(),
            &[false, false],
            true,
        );
        assert_eq!(normalized.as_ref().len(), 3);
        assert_eq!(text_head_lookups(), 0);
    }

    #[test]
    fn identity_bearing_system_head_keeps_the_canonical_lookup() {
        let mut session = Session::new();
        reset_text_head_lookups();
        let identity = Symbol::with_identity(SYSTEM_CONTEXT, "Plus", 7);
        let normalized =
            dispatch_arguments(&mut session, identity, plus_args(), &[false, false], true);
        assert_eq!(normalized.as_ref().len(), 3);
        assert_eq!(text_head_lookups(), 1);
    }

    #[test]
    fn admission_reuses_an_identity_free_handle() {
        reset_text_head_lookups();
        let mut session = Session::new();
        let _ = admit_system_name(&mut session, Symbol::system("Association"));
        assert_eq!(text_head_lookups(), 0);
        let identity = Symbol::with_identity(SYSTEM_CONTEXT, "Association", 9);
        let _ = admit_system_name(&mut session, identity);
        assert_eq!(text_head_lookups(), 1);
    }
}

mod stability {
    use super::super::*;

    #[test]
    fn canonical_association_literal_fast_path_requires_flat_distinct_stable_entries() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let mut session = Session::new();
        for (source, expected) in [
            ("<||>", true),
            ("<|a -> 1, b -> 2|>", true),
            ("<|a -> <|x -> 1, y -> 2|>, b -> 3|>", true),
            ("<|a -> {1, 2}|>", true),
            ("<|a -> (b :> 1 + 2)|>", true),
            ("<|a -> 1, a -> 2|>", false),
            ("<|a -> 1 + 2|>", false),
            ("<|a :> 1|>", false),
            ("<|Key[k] -> 1|>", false),
            ("<|a -> Key[k]|>", false),
            ("<|a -> ((1 + 2) :> 3)|>", false),
            ("<|a -> Rule[b]|>", false),
            ("Association[{a -> 1}]", false),
            ("Association[Rule[a, 1], Rule[a, 2]]", false),
        ] {
            let expr = session.lower_text(source).unwrap();
            assert_eq!(
                stable_association_literal(&mut session, &expr),
                expected,
                "{source}"
            );
            if expected {
                assert!(
                    session.cached_expr_is_evaluation_stable(&expr),
                    "hosted literal must also be cache-stable: {source}"
                );
            }
        }
        session.eval_text("x = 5").unwrap();
        let dynamic = session.lower_text("<|a -> x|>").unwrap();
        assert!(!stable_association_literal(&mut session, &dynamic));
        let wide = format!(
            "Association[{}]",
            (1..=17)
                .map(|i| format!("Rule[k{i}, {i}]"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let wide = session.lower_text(&wide).unwrap();
        assert!(!stable_association_literal(&mut session, &wide));
    }

    #[test]
    fn pattern_blank_constructor_stability_rejects_dynamic_heads_and_bodies() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let mut session = Session::new();
        let stable = session
            .lower_text("List[Pattern[b, Blank[]], {1, {2, b}}]")
            .unwrap();
        assert!(stable_data(&mut session, &stable));
        assert!(session.cached_expr_is_evaluation_stable(&stable));

        let mut own_value = Session::new();
        own_value.eval_text("b = 5").unwrap();
        let shadowed = own_value.lower_text("Pattern[b, Blank[]]").unwrap();
        assert!(!stable_data(&mut own_value, &shadowed));
        assert_eq!(
            own_value
                .eval_text("Pattern[b, Blank[]]")
                .unwrap()
                .value
                .to_string(),
            "Pattern[5, Blank[]]"
        );

        let mut upvalue = Session::new();
        upvalue.eval_text("b /: Pattern[b, x_] := 42").unwrap();
        let guarded = upvalue.lower_text("Pattern[b, Blank[]]").unwrap();
        assert!(!stable_data(&mut upvalue, &guarded));
        assert_eq!(
            upvalue
                .eval_text("Pattern[b, Blank[]]")
                .unwrap()
                .value
                .to_string(),
            "42"
        );

        let mut redefined = Session::new();
        for source in [
            "Unprotect[Pattern]",
            "Pattern[b_, Blank[]] := 42",
            "Protect[Pattern]",
        ] {
            let outcome = redefined.eval_text(source).unwrap();
            assert!(
                outcome.messages.is_empty(),
                "{source}: {:?}",
                outcome.messages
            );
        }
        assert_eq!(
            redefined
                .eval_text("Pattern[b, Blank[]]")
                .unwrap()
                .value
                .to_string(),
            "42"
        );
        let redefined_expr = redefined.lower_text("Pattern[b, Blank[]]").unwrap();
        assert!(!stable_data(&mut redefined, &redefined_expr));

        let mut blank_redefined = Session::new();
        for source in ["Unprotect[Blank]", "Blank[] := 7", "Protect[Blank]"] {
            let outcome = blank_redefined.eval_text(source).unwrap();
            assert!(
                outcome.messages.is_empty(),
                "{source}: {:?}",
                outcome.messages
            );
        }
        assert_eq!(
            blank_redefined
                .eval_text("Blank[]")
                .unwrap()
                .value
                .to_string(),
            "7"
        );
        let blank_expr = blank_redefined.lower_text("Blank[]").unwrap();
        assert!(!stable_data(&mut blank_redefined, &blank_expr));

        let mut attributes = Session::new();
        for source in ["Unprotect[Pattern]", "SetAttributes[Pattern, Flat]"] {
            let outcome = attributes.eval_text(source).unwrap();
            assert!(
                outcome.messages.is_empty(),
                "{source}: {:?}",
                outcome.messages
            );
        }
        let changed = attributes.lower_text("Pattern[b, Blank[]]").unwrap();
        assert!(!stable_data(&mut attributes, &changed));
    }
}

mod numeric_calls {
    use super::super::*;
    use crate::runtime::{BuiltinSpec, MemoryGrowthContract};

    fn install_test_comparisons(session: &mut Session) {
        fn compare(
            _session: &mut Session,
            head: &Expr,
            args: &SharedArgs,
        ) -> Result<Expr, EvalError> {
            let name = expr_as_symbol(head).expect("comparison head").name();
            let values = args
                .iter()
                .map(|arg| match arg {
                    Expr::Atom(Atom::Integer(value)) => {
                        value.to_string().parse::<i64>().expect("test integer")
                    }
                    other => panic!("unexpected comparison operand: {other:?}"),
                })
                .collect::<Vec<_>>();
            let result = match name {
                "Greater" => values.windows(2).all(|pair| pair[0] > pair[1]),
                "Less" => values.windows(2).all(|pair| pair[0] < pair[1]),
                "GreaterEqual" => values.windows(2).all(|pair| pair[0] >= pair[1]),
                "LessEqual" => values.windows(2).all(|pair| pair[0] <= pair[1]),
                "Equal" => values.windows(2).all(|pair| pair[0] == pair[1]),
                "Unequal" => {
                    let mut seen = std::collections::BTreeSet::new();
                    values.iter().all(|value| seen.insert(*value))
                }
                _ => panic!("unexpected comparison head: {name}"),
            };
            Ok(system_expr(if result { "True" } else { "False" }))
        }
        for name in [
            "Greater",
            "Less",
            "GreaterEqual",
            "LessEqual",
            "Equal",
            "Unequal",
        ] {
            session.register_vm_fixture(
                BuiltinSpec::ordinary(
                    name,
                    "test comparison",
                    compare,
                    MemoryGrowthContract::Delegated,
                )
                .protected(),
            );
        }
    }

    fn numeric_call(expr: &Expr) -> (Symbol, &SharedArgs) {
        let Expr::Call { head, args } = expr else {
            panic!("expected a call, got {expr:?}");
        };
        let Expr::Atom(Atom::Symbol(symbol)) = head.as_ref() else {
            panic!("expected a symbol head, got {head:?}");
        };
        (*symbol, args)
    }

    #[test]
    fn literal_numeric_call_evaluates_canonical_plus_and_total() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let mut session = Session::new();
        install_test_comparisons(&mut session);
        for (source, expected) in [
            ("Plus[1, 2, 3]", "6"),
            ("Plus[1/2, 1/3]", "5/6"),
            ("Total[{3, 6}]", "9"),
            ("Total[{}]", "0"),
            ("Greater[-1, 0]", "False"),
            ("Greater[1, 0]", "True"),
            ("Less[1, 2]", "True"),
            ("GreaterEqual[0, 1]", "False"),
            ("LessEqual[1, 1]", "True"),
            ("Equal[1, 1]", "True"),
            ("Equal[1, 2]", "False"),
            ("Unequal[1, 2]", "True"),
            ("Greater[3, 2, 1]", "True"),
        ] {
            let expr = session.lower_text(source).unwrap();
            let (name, args) = numeric_call(&expr);
            let value = Machine::literal_numeric_call(&mut session, name, args)
                .unwrap()
                .unwrap_or_else(|| panic!("fast path declined {source}"));
            assert_eq!(value.to_string(), expected, "{source}");
        }
        for source in [
            "Plus[\"a\", \"b\"]",
            "Plus[1, x]",
            "Total[\"abc\"]",
            "Total[{1, x}]",
            "Total[{1, 2}, 2]",
            "Total[1]",
            "Total[{1, {2}}]",
            "Greater[1, \"a\"]",
            "Greater[\"a\", \"b\"]",
            "Greater[1]",
            "Equal[1, x]",
            "Unequal[\"a\", \"b\"]",
        ] {
            let expr = session.lower_text(source).unwrap();
            let (name, args) = numeric_call(&expr);
            assert!(
                Machine::literal_numeric_call(&mut session, name, args)
                    .unwrap()
                    .is_none(),
                "{source}"
            );
        }
    }

    #[test]
    fn literal_numeric_call_declines_changed_definitions_and_attributes() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let cases: [(&[&str], &str); 6] = [
            (
                &["Unprotect[Plus]", "Plus[a_, b_] := 42", "Protect[Plus]"],
                "Total[{3, 6}]",
            ),
            (
                &["Unprotect[Total]", "Total[x_] := 7", "Protect[Total]"],
                "Total[{3, 6}]",
            ),
            (
                &["Unprotect[Plus]", "ClearAttributes[Plus, Flat]"],
                "Plus[1, 2]",
            ),
            (
                &[
                    "Unprotect[List]",
                    "SetAttributes[List, Orderless]",
                    "Protect[List]",
                ],
                "Total[{3, 6}]",
            ),
            (
                &[
                    "Unprotect[Greater]",
                    "Greater[a_, b_] := True",
                    "Protect[Greater]",
                ],
                "Greater[-1, 0]",
            ),
            (
                &["Unprotect[Less]", "SetAttributes[Less, Listable]"],
                "Less[1, 2]",
            ),
        ];
        for (setup, source) in cases {
            let mut session = Session::new();
            install_test_comparisons(&mut session);
            for line in setup {
                let outcome = session.eval_text(line).unwrap();
                assert!(
                    outcome.messages.is_empty(),
                    "{line}: {:?}",
                    outcome.messages
                );
            }
            let expr = session.lower_text(source).unwrap();
            let (name, args) = numeric_call(&expr);
            assert!(
                Machine::literal_numeric_call(&mut session, name, args)
                    .unwrap()
                    .is_none(),
                "{setup:?} / {source}"
            );
        }
    }

    #[test]
    fn push_expression_evaluates_literal_numeric_calls_without_emitting_blocks() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let mut session = Session::new();
        install_test_comparisons(&mut session);
        let entry = session.lower_text("Null").unwrap();
        let mut machine = Machine::new(&session, entry).unwrap();
        let blocks = machine.program.blocks.len();
        for (source, expected) in [
            ("Plus[1, 2, 3]", "6"),
            ("Total[{3, 6}]", "9"),
            ("Greater[-1, 0]", "False"),
        ] {
            let expr = session.lower_text(source).unwrap();
            let before = machine.values.len();
            machine.push_expression(&mut session, expr, false).unwrap();
            assert_eq!(machine.values.len(), before + 1);
            assert_eq!(machine.values.last().unwrap().to_string(), expected);
        }
        assert_eq!(
            machine.program.blocks.len(),
            blocks,
            "literal numeric calls must not emit temporary bytecode"
        );
    }
}
