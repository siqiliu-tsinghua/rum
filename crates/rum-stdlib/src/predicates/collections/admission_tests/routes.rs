//! The saved builtin enters the native implementation even though the
//! installed name is reconstructed. The expected calls are fixed here.
use super::*;

#[test]
fn all_relations_compare_every_pair_even_after_an_early_match() {
    for (name, alias, expected) in [
        ("ContainsAll", "SavedAll", "False"),
        ("ContainsAny", "SavedAny", "True"),
        ("ContainsExactly", SAVED, "False"),
        ("ContainsNone", "SavedNone", "False"),
        ("ContainsOnly", "SavedOnly", "True"),
        ("SubsetQ", "SavedSubset", "False"),
        ("DisjointQ", "SavedDisjoint", "False"),
        ("IntersectingQ", "SavedIntersecting", "True"),
    ] {
        let mut s = installed(Some(AMPLE));
        if alias != SAVED {
            let spec = *s
                .registered_builtin_specs()
                .find(|b| b.name == name)
                .unwrap();
            s.register_builtin(BuiltinSpec::ordinary(
                alias,
                "invoke a saved relation",
                spec.handler.unwrap(),
                spec.memory_growth,
            ));
        }
        for route in [name, alias] {
            let source = format!(
                "{route}[{{1,2}},{{1,2,3}},SameTest->Function[{{x,y}},Print[10*x+y];x==y]]"
            );
            let result = s.eval_request(&source).unwrap();
            assert_eq!(result.value, system_expr(expected), "{route}");
            assert_eq!(
                result.prints,
                ["11", "12", "13", "21", "22", "23"],
                "{route}"
            );
            let events = s.test_take_relation_events();
            assert_eq!(
                events[0].0,
                if route == name {
                    "vm handler"
                } else {
                    "native handler"
                }
            );
            assert_eq!(s.test_relation_working_bytes(), 0);
        }
    }
}

#[test]
fn grouped_rule_wait_thaws_only_the_pending_suffix() {
    for route in [VM, SAVED] {
        for limit in [None, Some(AMPLE)] {
            let mut s = installed(limit);
            let call = format!(
                r#"a=0;{route}[{{1}},{{2}},SameTest:>(a=10*a+1;False&),{{SameTest:>(InputString["rule"];a=10*a+2;False&),SameTest:>(a=10*a+3;True&)}},SameTest:>(a=10*a+4;Function[InputString["pair"];True])]"#
            );
            for (pending, prompt) in [
                (s.eval_request(&call).unwrap_err(), "rule"),
                (s.resume_eval_request_with_input("go").unwrap_err(), "pair"),
            ] {
                assert!(
                    matches!(pending.error,SessionRequestError::InputRequired{request} if request.prompt==prompt)
                );
            }
            assert_eq!(
                s.resume_eval_request_with_input("go").unwrap().value,
                system_expr("True")
            );
            assert_eq!(
                s.eval_request("a").unwrap().value,
                Expr::small_integer(1234)
            );
            assert_eq!(s.test_relation_working_bytes(), 0);
            if let Some(snapshot) = s.retention_snapshot() {
                assert_eq!((snapshot.live, snapshot.bytes), (0, Some(0)));
            }
        }
    }
}

#[test]
fn failed_snapshot_restore_retires_a_parked_comparison() {
    for route in [VM, SAVED] {
        for rhs in [
            r#":>InputString["rule"]"#,
            r#"->Function[InputString["pair"]]"#,
        ] {
            let mut s = installed(Some(AMPLE));
            let source = format!("prior=41\n{route}[{{1}},{{2}},SameTest{rhs}]\nprior=0");
            let failure = s.restore_snapshot_request(&source).unwrap_err();
            assert!(
                matches!(failure.error, SessionRequestError::Other { message }
                if message == "snapshot restore unexpectedly requested input")
            );
            assert!(s.pending_input_request().is_none());
            assert_eq!(s.test_relation_working_bytes(), 0);
            assert_eq!(
                s.eval_request("prior+1").unwrap().value,
                Expr::small_integer(42)
            );
            let snapshot = s.encode_binary_snapshot().unwrap();
            let mut restored = installed(Some(AMPLE))
                .import_binary_snapshot(&snapshot)
                .unwrap();
            let check = format!("{route}[{{prior}},{{41}},SameTest->SameQ]");
            assert_eq!(
                restored.eval_request(&check).unwrap().value,
                system_expr("True")
            );
        }
    }
}

#[test]
fn nested_memory_refusal_reaches_the_inner_fallback_once() {
    for route in [VM, SAVED] {
        let mut s = installed(Some(524_288));
        let source = format!(
            r#"MemoryConstrained[WithCleanup[{route}[Range[1024],Range[1024],SameTest->StopPair],Print["release"]],800000,(Print["fallback"];blocked)]"#
        );
        let done = s.eval_request(&source).unwrap();
        let events = s.test_take_relation_events();
        matrix(&events, route);
        assert!(!names(&events).contains(&"allocate"));
        assert_eq!(done.termination, None);
        assert_eq!(done.value.to_string(), "blocked");
        assert_eq!(done.prints, ["release", "fallback"]);
        assert_eq!(s.test_relation_working_bytes(), 0);
        assert_eq!(s.eval_request("1").unwrap().value, Expr::small_integer(1));
    }
}

#[test]
fn a_pair_installing_the_first_limit_sees_the_noncontiguous_rule_buffer() {
    fn observe(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
        assert!(s.active_memory_limit().is_some());
        s.test_note_relation("armed pair", 0, 0);
        Ok(system_expr("True"))
    }
    let retained = |mixed: bool, len: usize| {
        let mut s = installed(None);
        s.register_builtin(BuiltinSpec::ordinary(
            "ProbeRules",
            "check the live prefixes under a nested limit",
            observe,
            Growth::NonAmplifying,
        ));
        let last = "SameTest->Function[MemoryConstrained[ProbeRules[],100000000]]";
        let last = if mixed {
            format!("{{{last}}}")
        } else {
            last.into()
        };
        let source = format!(
            r#"SavedExactly[{{1}},{{1}},SameTest->"{}",{last}]"#,
            "a".repeat(len)
        );
        assert_eq!(s.eval_request(&source).unwrap().value, system_expr("True"));
        let events = s.test_take_relation_events();
        let pair = events.iter().find(|e| e.0 == "armed pair").unwrap();
        eprintln!("first limit mixed={mixed} len={len}: {pair:?}");
        assert_eq!(s.test_relation_working_bytes(), 0);
        pair.4
    };
    // One resolved rule in both cases, one additional active flat slice
    // only for the noncontiguous suffix. The immutable call belongs to S.
    for (mixed, copies) in [(false, 1), (true, 2)] {
        assert_eq!(retained(mixed, 8193) - retained(mixed, 1), copies * 8192);
    }
}
