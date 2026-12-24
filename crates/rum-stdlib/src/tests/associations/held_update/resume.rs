use super::*;
use rum_runtime::SessionRequestError;

// Compare each suspended path with a fresh request with all responses queued.
// Check the prompt sequence and cumulative effects as well as the final owner.
fn resumed(source: &str, answers: &[(&str, &str)], expected: &str, messages: &[(&str, &str)]) {
    let mut s = core_session();
    let mut result = s.eval_request(source);
    for &(prompt, answer) in answers {
        let failure = result.expect_err("missing suspension");
        let SessionRequestError::InputRequired { request } = failure.error else {
            panic!("expected input, got {:?}", failure.error);
        };
        assert_eq!(request.prompt, prompt, "{source}");
        result = s.resume_eval_request_with_input(answer);
    }
    let result = result.unwrap();
    assert_eq!(result.value.to_string(), expected, "{source}");
    assert_eq!(
        result
            .messages
            .iter()
            .map(|m| (m.symbol.as_str(), m.tag.as_str()))
            .collect::<Vec<_>>(),
        messages,
        "{source}"
    );

    let mut queued = core_session();
    for &(_, answer) in answers {
        queued.queue_input_response(answer);
    }
    let ready = queued.eval_request(source).unwrap();
    assert_eq!(result.value, ready.value, "{source}");
    assert_eq!(result.messages, ready.messages, "{source}");
    assert_eq!(result.prints, ready.prints, "{source}");
}

#[test]
fn rhs_two_selectors_and_update_resume_exactly_once() {
    resumed(
        r#"a=<|k->0|>; b=a; seen={};
           f[v_]:=(AppendTo[seen,update];InputString["apply"];a=<|x->0|>;v+3);
           r=ApplyTo[a[[(AppendTo[seen,first];InputString["outer"];a={1};1),
                        (AppendTo[seen,second];InputString["inner"];a={<|j->7|>};-1)]],
                     (AppendTo[seen,rhs];InputString["rhs"];f)];
           {r,a,b,seen}"#,
        &[("rhs", "0"), ("outer", "1"), ("inner", "2"), ("apply", "3")],
        "List[10, List[Association[Rule[j, 10]]], Association[Rule[k, 0]], List[rhs, first, second, update]]",
        &[],
    );
}

#[test]
fn resumed_rhs_and_selected_key_survive_a_second_pause() {
    resumed(
        r#"a=<|"a"->{1},"b"->{2}|>; {AppendTo[a[[InputString["key"]]], InputString["item"]],a}"#,
        &[("item", "new"), ("key", "b")],
        r#"List[List[2, "new"], Association[Rule["a", List[1]], Rule["b", List[2, "new"]]]]"#,
        &[],
    );
    resumed(
        r#"a=<|"a"->1|>; {a[[Key[InputString["key"]]]]+=InputString["rhs"],a}"#,
        &[("rhs", "keep"), ("key", "missing")],
        r#"List["keep", Association[Rule["a", 1]]]"#,
        &[("Set", "kval")],
    );
}

#[test]
fn suspended_group_and_delayed_postfix_keep_their_targets() {
    resumed(
        r#"a=<|k->1,j->2|>;{ApplyTo[a[[(InputString["group"];{2,1})]],v|->(InputString["update"];v+10)],a}"#,
        &[("group", "go"), ("update", "go")],
        "List[List[12, 11], Association[Rule[k, 11], Rule[j, 12]]]",
        &[],
    );
    resumed(
        r#"n=0;a=<|k:>(n++;InputString["current"];7)|>;{a[[1]]++,a,n}"#,
        &[("current", "go")],
        "List[7, Association[Rule[k, 8]], 1]",
        &[],
    );
}

#[test]
fn resume_rechecks_protection_and_removal_on_both_sides_of_the_update() {
    for (action, tag, owner) in [
        ("Protect[a]", "wrsym", r#"Association[Rule["k", 2]]"#),
        ("Remove[a]", "argform", r#"Removed["a"]"#),
    ] {
        resumed(
            &format!(r#"a=<|"k"->2|>;{{a[[(InputString["key"];{action};"k")]]+=7,a}}"#),
            &[("key", "go")],
            &format!("List[7, {owner}]"),
            &[("Set", tag)],
        );
        resumed(
            &format!(
                r#"a=<|"k"->2|>;f[v_]:=(InputString["update"];{action};v+3);{{a[[1]]//=f,a}}"#
            ),
            &[("update", "go")],
            &format!("List[f, {owner}]"),
            &[("Set", tag)],
        );
    }
}

#[test]
fn every_spelling_resumes_prepared_operands_and_a_mixed_selector() {
    for (form, case) in spellings() {
        let Case {
            old,
            result,
            new,
            rhs,
            ..
        } = *case;
        let mut answers = Vec::new();
        let mut call = form.to_owned();
        if !rhs.is_empty() {
            call = call.replace(rhs, &format!(r#"(InputString["rhs"];{rhs})"#));
            answers.push(("rhs", "r"));
        }
        call = call.replace(
            '@',
            r#"a[[(InputString["outer"];1), Key[InputString["inner"]]]]"#,
        );
        answers.extend([("outer", "o"), ("inner", "k")]);
        resumed(
            &format!(r#"a={{<|j->0,"k"->{old}|>}};{{{call},a}}"#),
            &answers,
            &format!(r#"List[{result}, List[Association[Rule[j, 0], Rule["k", {new}]]]]"#),
            &[],
        );
    }
}

#[test]
fn vm_resumes_the_exact_evaluated_selector() {
    resumed(
        r#"a=<|x->1,y->2|>;a[[(InputString["index"];2)]]+=4;a"#,
        &[("index", "go")],
        "Association[Rule[x, 1], Rule[y, 6]]",
        &[],
    );
}

#[test]
fn completed_rhs_crosses_an_input_wait_without_repeating_a_diagnostic() {
    resumed(
        r#"a=<|k->1|>;a[[(InputString["which"];1)]]+=Part[{},3]"#,
        &[("which", "1")],
        "Plus[1, Part[List[], 3]]",
        &[("Part", "partw")],
    );
}

#[test]
fn suspended_apply_keeps_the_alias_and_snapshot_after_writable_rebinding() {
    resumed(
        r#"a=<|old->{1}|>;b=a;seen={};
           {ApplyTo[a[[(AppendTo[seen,2];InputString["first"];-1),
                       (AppendTo[seen,3];InputString["last"];a=<|new->{7}|>;1)]],
                    (AppendTo[seen,1];InputString["rhs"];
                     Function[z,(AppendTo[seen,4];InputString["update"];a={0};z+2)])],a,b,seen}"#,
        &[("rhs", "1"), ("first", "1"), ("last", "1"), ("update", "1")],
        "List[9, Association[Rule[new, List[9]]], Association[Rule[old, List[1]]], List[1, 2, 3, 4]]",
        &[],
    );
}

#[test]
fn suspended_key_then_delayed_postfix_reads_the_current_value_once() {
    resumed(
        r#"seen={};a=<|k:>(AppendTo[seen,1];InputString["current"];9)|>;
           {a[[(InputString["key"];Key[k])]]++,a,seen}"#,
        &[("key", "1"), ("current", "1")],
        "List[9, Association[Rule[k, 10]], List[1]]",
        &[],
    );
}

#[test]
fn suspended_bulk_selection_keeps_the_rhs_and_selector_order() {
    resumed(
        r#"a=<|x->1,y->2|>;{a[[(InputString["group"];{-1,1})]]+=(InputString["rhs"];{3,7}),a}"#,
        &[("rhs", "1"), ("group", "1")],
        "List[List[5, 8], Association[Rule[x, 8], Rule[y, 5]]]",
        &[],
    );
}
