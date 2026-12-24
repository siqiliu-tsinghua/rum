use super::*;

#[test]
fn groups_read_in_selector_order_and_store_in_key_order() {
    let mut s = core_session();
    for sel in [
        "{2,1}",
        "{-1,-2}",
        r#"{"j","k"}"#,
        r#"{Key["j"],"k"}"#,
        "2;;1;;-1",
    ] {
        clean(
            &mut s,
            &format!(r#"a=<|"k"->1,"j"->2|>;b=a;{{a[[{sel}]]+={{10,20}},a,b}}"#),
            r#"List[List[12, 21], Association[Rule["k", 21], Rule["j", 12]], Association[Rule["k", 1], Rule["j", 2]]]"#,
        );
    }
    clean(
        &mut s,
        "a=<|x->1,y->2|>;{a[[{1,1}]]+={3,4},a}",
        "List[List[4, 5], Association[Rule[x, 5], Rule[y, 2]]]",
    );
    clean(
        &mut s,
        "a=<|x->1,y->2|>;{a[[{}]]+=7,a}",
        "List[List[], Association[Rule[x, 1], Rule[y, 2]]]",
    );
}

#[test]
fn extreme_strides_stop_at_the_selected_endpoint() {
    for stride in [isize::MIN, isize::MAX] {
        clean(
            &mut core_session(),
            &format!("a=<|k->1|>;{{a[[1;;1;;{stride}]]+=1,a}}"),
            "List[List[2], Association[Rule[k, 2]]]",
        );
    }
}

#[test]
fn every_spelling_acts_on_the_group_as_a_single_list() {
    let mut s = core_session();
    for (form, case) in spellings() {
        let (result, first, second) = case.group;
        for sel in ["All", "1;;2", "{1,-1}", "{Key[x],Key[y]}"] {
            let call = form.replace('@', &format!("a[[{sel}]]"));
            clean(
                &mut s,
                &format!("a=<|x->6,y->12|>;{{{call},a}}"),
                &format!("List[{result}, Association[Rule[x, {first}], Rule[y, {second}]]]"),
            );
        }
    }
    clean(
        &mut s,
        "a=<|x->6,y->12|>;{ApplyTo[a[[All]],Reverse],a}",
        "List[List[12, 6], Association[Rule[x, 12], Rule[y, 6]]]",
    );
}

#[test]
fn groups_at_multiple_depths_preserve_list_valued_leaves() {
    let mut s = core_session();
    clean(
        &mut s,
        "a={<|k->{1,2}|>,<|j->{3,4}|>};{a[[All,1,All]]+=9,a}",
        "List[List[List[10, 11], List[12, 13]], List[Association[Rule[k, List[10, 11]]], Association[Rule[j, List[12, 13]]]]]",
    );
    clean(
        &mut s,
        "a=<|k->{1,2},j->{3,4}|>;{a[[{1}]]+=9,a}",
        "List[List[List[10, 11]], Association[Rule[k, List[10, 11]], Rule[j, List[3, 4]]]]",
    );
    check(
        &mut s,
        "a=<|k->1,j->2|>;{a[[All]]//=(v|->(Print[v];Reverse[v])),a}",
        "List[List[2, 1], Association[Rule[k, 2], Rule[j, 1]]]",
        &[],
        &["{1, 2}"],
    );
}

#[test]
fn one_bad_member_refuses_the_whole_group_before_guest_code() {
    for (sel, symbol, tag) in [
        ("{1,3}", "Part", "partw"),
        ("{1,0}", "Set", "argform"),
        (r#"{1,"j"}"#, "Set", "argform"),
        (r#"{"k","missing"}"#, "Set", "kval"),
        ("{Key[k],Key[j]}", "Set", "kval"),
        ("1;;3", "Part", "partw"),
        ("1;;2;;0", "Set", "argform"),
    ] {
        check(
            &mut core_session(),
            &format!(r#"a=<|"k":>Print[1],"j"->2|>;f[v_]:=Print[v];{{ApplyTo[a[[{sel}]],f],a}}"#),
            r#"List[f, Association[RuleDelayed["k", Print[1]], Rule["j", 2]]]"#,
            &[(symbol, tag)],
            &[],
        );
    }
}

#[test]
fn positional_group_preserves_both_rules() {
    clean(
        &mut core_session(),
        "a=<|x->1,y->2|>;a[[{1,2}]]+=9;a",
        "Association[Rule[x, 10], Rule[y, 11]]",
    );
}
