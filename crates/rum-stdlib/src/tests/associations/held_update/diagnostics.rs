use super::*;

#[test]
fn every_spelling_requires_an_existing_key() {
    let mut s = core_session();
    for (form, case) in spellings() {
        let rhs = case.rhs;
        for sel in [r#""new""#, r#"Key["new"]"#] {
            let call = form.replace('@', &format!("a[[{sel}]]"));
            let result = if rhs.is_empty() {
                r#"Missing["KeyAbsent", Key["new"]]"#
            } else {
                rhs
            };
            check(
                &mut s,
                &format!("a=<|k->1|>;{{{call},a}}"),
                &format!("List[{result}, Association[Rule[k, 1]]]"),
                &[("Set", "kval")],
                &[],
            );
        }
    }
}

#[test]
fn missing_key_does_not_run_update_or_append() {
    let mut s = core_session();
    check(
        &mut s,
        r#"a=<||>;f[x_]:=(Print[x];8);ApplyTo[a[["new"]],(Print[1];f)]"#,
        "f",
        &[("Set", "kval")],
        &["1"],
    );
    clean(&mut s, "a", "Association[]");
    clean(
        &mut s,
        r#"a[["new"]]=9;a"#,
        r#"Association[Rule["new", 9]]"#,
    );
}

#[test]
fn earliest_inaccessible_step_quotes_the_evaluated_specification() {
    let mut s = core_session();
    for (selectors, symbol, tag, text) in [
        (
            "Key[f[1]],0",
            "Set",
            "kval",
            "The value for the key f[1] does not exist.",
        ),
        (
            "-3,0",
            "Part",
            "partw",
            "Part -3 of Association[Rule[k, List[1]], Rule[j, 2]] does not exist.",
        ),
        (
            "1,2,0",
            "Part",
            "partw",
            "Part 2 of List[1] does not exist.",
        ),
        (
            "i,0",
            "Part",
            "partd",
            "Part specification Part[Association[Rule[k, List[1]], Rule[j, 2]], 2, 0] is longer than depth of object.",
        ),
        (
            "1,-1",
            "Set",
            "argform",
            "expected a positive machine-sized integer Part selector, got -1",
        ),
        (
            "0",
            "Set",
            "argform",
            "expected a nonzero machine-sized integer, string or Key[expr] Part selector for an Association, got 0",
        ),
    ] {
        let source = format!("i=2;a=<|k->{{1}},j->2|>;a[[{selectors}]]+=(Print[1];4+5)");
        let out = s.eval_text(&source).unwrap();
        assert_eq!(out.value.to_string(), "9", "{source}");
        assert_eq!(out.prints, ["1"]);
        assert_eq!(out.messages.len(), 1, "{source}");
        let m = &out.messages[0];
        assert_eq!(
            (m.symbol.as_str(), m.tag.as_str(), m.text.as_str()),
            (symbol, tag, text),
            "{source}"
        );
        clean(&mut s, "a", "Association[Rule[k, List[1]], Rule[j, 2]]");
    }
}

#[test]
fn malformed_selectors_and_containers_do_not_mutate() {
    let mut s = core_session();
    let overflow = (isize::MAX as u128 + 1).to_string();
    for sel in [
        "x",
        "1/2",
        "Global`Key[k]",
        "1,1",
        "2,0",
        "2,-1",
        "2,Key[k]",
        &overflow,
    ] {
        check(
            &mut s,
            &format!("a=<|k->f[7],j->{{1,2}}|>;a[[{sel}]]+=5"),
            "5",
            &[("Set", "argform")],
            &[],
        );
        clean(
            &mut s,
            "a",
            "Association[Rule[k, f[7]], Rule[j, List[1, 2]]]",
        );
    }
    check(
        &mut s,
        "a=<|k->1|>;a[[f[1]]]+=5",
        "5",
        &[("Part", "pkspec1"), ("Set", "pkspec1")],
        &[],
    );
    clean(&mut s, "a", "Association[Rule[k, 1]]");
    check(
        &mut s,
        "a=<|k->1|>;a[[Key[]]]+=5",
        "5",
        &[("Key", "argx"), ("Set", "argform")],
        &[],
    );
    check(&mut s, "a[[2]]++", "$Failed", &[("Part", "partw")], &[]);
    check(
        &mut s,
        "AppendTo[a[[1]],5]",
        "5",
        &[("AppendTo", "normal")],
        &[],
    );
    clean(&mut s, "a", "Association[Rule[k, 1]]");
}

#[test]
fn atomic_append_and_prepend_refusals_quote_the_evaluated_part_call() {
    for head in ["AppendTo", "PrependTo"] {
        for (source, part, result, prints) in [
            (
                "a=<|k->1|>;{@[a[[1]],2+3],a}",
                "Part[a, 1]",
                "List[5, Association[Rule[k, 1]]]",
                &[][..],
            ),
            (
                r#"b={<|"k":>(Print[3];1)|>};key="k";{@[b[[(Print[2];1),Key[key]]],(Print[1];2+3)],b}"#,
                r#"Part[b, 1, Key["k"]]"#,
                r#"List[5, List[Association[RuleDelayed["k", CompoundExpression[Print[3], 1]]]]]"#,
                &["1", "2", "3"][..],
            ),
        ] {
            let source = source.replace('@', head);
            let out = core_session().eval_text(&source).unwrap();
            assert_eq!(out.value.to_string(), result, "{source}");
            assert_eq!(out.prints, prints, "{source}");
            assert_eq!(out.messages.len(), 1, "{source}");
            let m = &out.messages[0];
            assert_eq!(
                (m.symbol.as_str(), m.tag.as_str()),
                (head, "normal"),
                "{source}"
            );
            assert_eq!(
                m.text,
                format!("Nonatomic expression expected at position 1 in {head}[{part}, 5]."),
                "{source}"
            );
        }
    }
}
