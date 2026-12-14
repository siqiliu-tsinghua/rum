//! Check each enabled family against an independent list, even when a
//! producer disappears on queued and paused paths at the same time.
use super::{Session, session};
use rum_runtime::LogicalProfileTestLease;

const PHASES: &[&str] = &[
    "evaluate.total",
    "evaluate.once_unstable",
    "evaluate_inner_unstable.total",
    "evaluate_inner_unstable.symbol",
    "evaluate_inner_unstable.call",
    "evaluate_atom_fast_path.total",
    "evaluate_atom_fast_path.stable_symbol",
    "evaluate_atom_fast_path.unstable_symbol",
    "evaluate_atom_fast_path.atom",
    "evaluate_atom_fast_path.call",
    "evaluate_call.total",
    "evaluate_call.head_eval",
    "evaluate_call.resume_after_head",
    "evaluate_call.dispatch",
    "call.stage.special_form",
    "call.stage.prepare_arguments",
    "call.stage.listable",
    "call.stage.up_values",
    "call.stage.down_values",
    "call.stage.sub_values",
    "call.stage.ordinary_builtin",
    "call.stage.function",
    "prepare_arguments.total",
    "prepare_arguments.evaluate_arg",
    "definition.rhs.total",
    "definition.rhs.evaluate",
    "down_values.direct_default_lookup",
    "down_values.compiled_matcher",
    "sub_values.compiled_matcher",
    "set.rhs.evaluate",
    "set.rhs.suspend",
    "set.finish",
    "set.try_list_destructuring",
    "set.try_association_lvalue",
    "set.prepare_lhs",
    "while.test.evaluate",
    "while.test.suspend",
    "while.body.evaluate",
    "while.body.suspend",
    "compound.item.evaluate",
    "compound.item.suspend",
    "function.apply.evaluate",
    "catch.eval.total",
    "catch.body.evaluate",
    "catch.resume_after_body",
    "module.eval.total",
    "module.resume_initializers",
    "module.initializer.evaluate",
    "module.body.evaluate",
];

const DEFINITIONS: &[&str] = &[
    "down_value_rhs_eval",
    "sub_value_rhs_eval",
    "up_value_rhs_eval",
];

const BUILTINS: &[&str] = &[
    "Input",
    "InputString",
    "Set",
    "SetDelayed",
    "Increment",
    "Rule",
    "Module",
    "While",
    "Catch",
    "Throw",
    "Return",
    "Plus",
    "AssociateTo",
    "Function",
    "CompoundExpression",
    "Map",
    "Scan",
    "Fold",
    "Stack",
    "Total",
    "Select",
];

pub(super) fn check(mode: &str, lease: &LogicalProfileTestLease) {
    let mut s = session();
    for setup in [
        "q=5",
        "Default[df]=3",
        "f[x_ /; True]:=x+1",
        "g[x_][y_] /; True:={x,y}",
        "t/:Plus[t,x_]:=x+1",
        "assoc=<||>",
    ] {
        let done = s.eval_request(setup).unwrap();
        assert!(done.messages.is_empty(), "{setup}");
    }
    rum_runtime::test_logical_profile_reset(lease);
    for (body, replies, expected) in [
        (
            r#"h[1,z,q,Input["a"],InputString["b"]]"#,
            &["6", "second"][..],
            r#"h[1,z,5,6,"second"]"#,
        ),
        ("f[3]", &[][..], "4"),
        ("g[1][2]", &[][..], "{1,2}"),
        ("t+2", &[][..], "3"),
        ("Default[df]", &[][..], "3"),
        ("p[2]=7", &[][..], "7"),
        ("b[x_]:=x", &[][..], "Null"),
        ("1->3", &[][..], "1->3"),
        ("q++", &[][..], "5"),
        ("Plus[{1,2},3]", &[][..], "{4,5}"),
        ("Function[Return[#+2]][4]", &[][..], "6"),
        ("Function[#+2]", &[][..], "Function[#+2]"),
        ("Map[Function[#+2],{3,4}]", &[][..], "{5,6}"),
        ("Scan[Function[#+2],{3,4},{1}]", &[][..], "Null"),
        ("Fold[Function[{u,v},u+v],8,{1,2}]", &[][..], "11"),
        ("Select[{3,6},Function[#>4]]", &[][..], "{6}"),
        ("Stack[]", &[][..], "{}"),
        ("Total[{3,4}]", &[][..], "7"),
        ("Module[{x=3},x+2]", &[][..], "5"),
        (
            r#"While[Input["test"],InputString["body"]]"#,
            &["True", "yes", "False"][..],
            "Null",
        ),
        ("Catch[1;Throw[8]]", &[][..], "8"),
        (r#"AssociateTo[assoc,"k"->3];assoc["k"]"#, &[][..], "3"),
    ] {
        let mut outcome = s.eval_request(body);
        for &reply in replies {
            let wait = outcome.unwrap_err();
            assert!(
                matches!(wait.error, super::SessionRequestError::InputRequired { .. }),
                "{body} {wait:?}"
            );
            outcome = s.resume_eval_request_with_input(reply);
        }
        let r = outcome.unwrap();
        assert_eq!(r.value, s.lower_text(expected).unwrap(), "{body}");
        assert!(
            r.messages.is_empty() && r.prints.is_empty() && r.termination.is_none(),
            "{body} {r:?}"
        );
        assert!(s.pending_input_request().is_none());
    }
    let rows = Session::logical_profile_test_rows();
    let check = |family: &str, needle: String, expected: bool| {
        let found = rows.iter().any(|(key, c)| {
            key.starts_with(family)
                && key
                    .split(", source:")
                    .next()
                    .is_some_and(|site| site.contains(&needle))
                && c[0] > 0
        });
        assert_eq!(found, expected, "admission {mode} {needle}");
    };
    for key in PHASES {
        check("Runtime {", format!("phase: \"{key}\""), mode != "disabled");
    }
    for kind in DEFINITIONS {
        check(
            "Definition {",
            format!("kind: \"{kind}\""),
            mode != "disabled",
        );
    }
    for name in BUILTINS {
        check(
            "Builtin {",
            format!("name: \"{name}\""),
            matches!(mode, "all" | "timing"),
        );
    }
    if mode == "disabled" {
        assert!(rows.is_empty());
    }
    Session::logical_profile_test_assert_quiescent();
}
