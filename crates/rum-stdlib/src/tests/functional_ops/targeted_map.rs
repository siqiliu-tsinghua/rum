use super::*;

mod subset_associations;

#[test]
fn mapat_mapthread_and_subsetmap_cover_current_first_pass_subset() {
    association_selectors();
    let mut session = core_session();

    assert_eq!(
        session
            .eval_text("MapAt[f, {{a, b}, {c, d}}, {All, 2}]")
            .unwrap()
            .value
            .to_string(),
        "List[List[a, f[b]], List[c, f[d]]]"
    );
    assert_eq!(
        session
            .eval_text("MapAt[f, <|a -> 1, b -> <|c -> 2|>|>, {Key[b], Key[c]}]")
            .unwrap()
            .value
            .to_string(),
        "Association[Rule[a, 1], Rule[b, Association[Rule[c, f[2]]]]]"
    );
    assert_eq!(
        session
            .eval_text("MapThread[f][{{a, b}, {c, d}}]")
            .unwrap()
            .value
            .to_string(),
        "List[f[a, c], f[b, d]]"
    );
    assert_eq!(
        session
            .eval_text("MapThread[f, {{{a, b}, {c, d}}, {{e, f}, {g, h}}}, 2]")
            .unwrap()
            .value
            .to_string(),
        "List[List[f[a, e], f[b, f]], List[f[c, g], f[d, h]]]"
    );
    assert_eq!(
        session
            .eval_text(
                "SubsetMap[Function[List[Last[Slot[1]], First[Slot[1]]]], {a, b, c, d}, {2, 4}]"
            )
            .unwrap()
            .value
            .to_string(),
        "List[a, d, c, b]"
    );
}

#[test]
fn nested_writeback_observes_prior_results_and_keeps_the_original() {
    association_visits();
    let mut session = core_session();
    let outcome = session
        .eval_text(
            "original = {{a, b}, {c, d}}; count = 0; calls = 0;
            mapped = MapAt[Function[(count = count + 1; hit[count, Slot[1]])],
                           original, {{1, -1}, {1, 2}, {1}}];
            subset = SubsetMap[Function[(calls = calls + 1; Reverse[Slot[1]])],
                               original, {{1, -1}, {1, 1}}];
            replaced = ReplaceAt[original, z_ :> wrap[z], {{1, -1}, {1, 2}, {1}}];
            {mapped, count, subset, calls, replaced, original}",
        )
        .unwrap();
    assert!(outcome.messages.is_empty());
    assert_eq!(
        outcome.value.to_string(),
        "List[List[hit[3, List[a, hit[2, hit[1, b]]]], List[c, d]], 3, \
         List[List[b, a], List[c, d]], 1, List[wrap[List[a, wrap[wrap[b]]]], List[c, d]], \
         List[List[a, b], List[c, d]]]"
    );
}

#[test]
fn map_at_evaluates_each_target_once_at_scale() {
    map_at_cursor_roots();
    association_storage();
    let mut session = core_session();

    let outcome = session
        .eval_text(
            "count = 0; values = Range[5000]; paths = List /@ Range[5000]; mapped = MapAt[Function[(count = count + 1; Slot[1])], values, paths]; {Length[mapped], First[mapped], Last[mapped], count}",
        )
        .unwrap();

    assert_eq!(outcome.value.to_string(), "List[5000, 1, 5000, 5000]");
}

#[test]
fn subset_map_validates_wide_disjoint_paths_at_scale() {
    let mut session = core_session();

    let outcome = session
        .eval_text(
            "count = 0; values = Range[5000]; paths = List /@ Range[5000]; mapped = SubsetMap[Function[(count = count + 1; Slot[1])], values, paths]; {Length[mapped], First[mapped], Last[mapped], count}",
        )
        .unwrap();

    assert_eq!(outcome.value.to_string(), "List[5000, 1, 5000, 1]");
}

#[test]
fn targeted_mapping_reports_only_explicit_missing_or_incompatible_paths() {
    association_diagnostics();
    let mut session = core_session();

    let missing_map_at = session.eval_text("MapAt[f, {a, b}, 3]").unwrap();
    assert_eq!(missing_map_at.value.to_string(), "List[a, b]");
    assert!(missing_map_at.messages.iter().any(|message| {
        message.symbol == "MapAt"
            && message.tag == "partw"
            && message.text == "Part 3 of List[a, b] does not exist."
    }));

    let all_map_at = session.eval_text("MapAt[f, {a, b}, {All, 3}]").unwrap();
    assert_eq!(all_map_at.value.to_string(), "List[a, b]");
    assert!(all_map_at.messages.is_empty());

    let successful_map_at = session.eval_text("MapAt[f, {a, b}, 1]").unwrap();
    assert_eq!(successful_map_at.value.to_string(), "List[f[a], b]");
    assert!(successful_map_at.messages.is_empty());

    let duplicate_subset = session
        .eval_text("SubsetMap[Reverse, {a, b}, {{1}, {1}}]")
        .unwrap();
    assert_eq!(duplicate_subset.value.to_string(), "List[a, b]");
    assert!(duplicate_subset.messages.iter().any(|message| {
        message.symbol == "SubsetMap"
            && message.tag == "path"
            && message.text == "Duplicate subset path List[1] is not allowed."
    }));

    let overlapping_subset = session
        .eval_text("SubsetMap[Reverse, {a, b}, {{1}, {1, 1}}]")
        .unwrap();
    assert_eq!(overlapping_subset.value.to_string(), "List[a, b]");
    assert!(overlapping_subset.messages.iter().any(|message| {
        message.symbol == "SubsetMap"
            && message.tag == "path"
            && message.text == "Overlapping subset paths List[1] and List[1, 1] are not allowed."
    }));

    let missing_subset = session
        .eval_text("SubsetMap[Reverse, {a, b}, {{3}}]")
        .unwrap();
    assert_eq!(missing_subset.value.to_string(), "List[a, b]");
    assert!(missing_subset.messages.iter().any(|message| {
        message.symbol == "SubsetMap"
            && message.tag == "path"
            && message.text.contains("part 3 of List[a, b] does not exist")
    }));

    let successful_subset = session
        .eval_text("SubsetMap[Reverse, {a, b, c}, {{1}, {3}}]")
        .unwrap();
    assert_eq!(successful_subset.value.to_string(), "List[c, b, a]");
    assert!(successful_subset.messages.is_empty());

    let indexed_duplicate = session
        .eval_text("SubsetMap[Reverse, Range[33], Join[List /@ Range[33], {{2}, {1}}]]")
        .unwrap();
    assert!(indexed_duplicate.messages.iter().any(|message| {
        message.symbol == "SubsetMap"
            && message.tag == "path"
            && message.text == "Duplicate subset path List[1] is not allowed."
    }));

    let indexed_overlap = session
        .eval_text("SubsetMap[Reverse, Range[33], Join[List /@ Range[33], {{2, 1}, {1, 1}}]]")
        .unwrap();
    assert!(indexed_overlap.messages.iter().any(|message| {
        message.symbol == "SubsetMap"
            && message.tag == "path"
            && message.text == "Overlapping subset paths List[1] and List[1, 1] are not allowed."
    }));
}

#[test]
fn targeted_mapping_builtins_report_current_argument_forms() {
    association_invalid_forms();
    let mut session = core_session();

    let map_at = session.eval_text("MapAt[f, expr, bad]").unwrap();
    assert_eq!(map_at.value.to_string(), "MapAt[f, expr, bad]");
    assert!(
        map_at
            .messages
            .iter()
            .any(|message| message.symbol == "MapAt" && message.tag == "argform")
    );

    let map_thread = session.eval_text("MapThread[f, expr, 0]").unwrap();
    assert_eq!(map_thread.value.to_string(), "MapThread[f, expr, 0]");
    assert!(
        map_thread
            .messages
            .iter()
            .any(|message| message.symbol == "MapThread" && message.tag == "argform")
    );

    let subset_map = session.eval_text("SubsetMap[f, expr, bad]").unwrap();
    assert_eq!(subset_map.value.to_string(), "SubsetMap[f, expr, bad]");
    assert!(
        subset_map
            .messages
            .iter()
            .any(|message| message.symbol == "SubsetMap" && message.tag == "argform")
    );
}

// The alias bypasses the MapAt VM cursor and enters the saved ordinary handler.
fn map_session() -> Session {
    let mut s = core_session();
    let spec = *s
        .registered_builtin_specs()
        .find(|spec| spec.name == "MapAt")
        .unwrap();
    s.register_builtin(rum_runtime::BuiltinSpec::ordinary(
        "NativeMapAt",
        "native MapAt",
        spec.handler.unwrap(),
        spec.memory_growth,
    ));
    s
}

fn map_cases(cases: &[(&str, &str)]) {
    let mut failures = Vec::new();
    for name in ["MapAt", "NativeMapAt"] {
        let mut s = map_session();
        for &(source, expected) in cases {
            let input = source.replace("MapAt", name);
            let result = s.eval_request(&input).unwrap();
            if !result.messages.is_empty() || result.value != s.lower_text(expected).unwrap() {
                failures.push(format!(
                    "{input} => {} {:?}, expected {expected}",
                    result.value, result.messages
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn association_selectors() {
    map_cases(&[
        ("MapAt[f,<|x->1,y->2|>,1]", "<|x->f[1],y->2|>"),
        ("MapAt[f,<|x->1,y->2|>,-1]", "<|x->1,y->f[2]|>"),
        ("MapAt[f,<|x->1,y->2|>,All]", "<|x->f[1],y->f[2]|>"),
        ("MapAt[f,All][<|x->1,y->2|>]", "<|x->f[1],y->f[2]|>"),
        ("MapAt[f,<|x->1,y->2|>,{{1},{2}}]", "<|x->f[1],y->f[2]|>"),
        (
            "MapAt[f,<|x->1,y->2,z->3|>,1;;-1;;2]",
            "<|x->f[1],y->2,z->f[3]|>",
        ),
        (
            "MapAt[f,<|x->1,y->2|>,Span[1,UpTo[4]]]",
            "<|x->f[1],y->f[2]|>",
        ),
        (
            "MapAt[f,<|a->{x,y},b->{z,t}|>,{{Key[b],1,-1},-1}]",
            "<|a->{x,f[y]},b->{z,f[f[t]]}|>",
        ),
        (
            r#"MapAt[f,<|"a"-><|b->{x}|>|>,{"a",1,-1}]"#,
            r#"<|"a"-><|b->{f[x]}|>|>"#,
        ),
        (
            "MapAt[f,{<|a-><|b->1|>|>},{-1,All,Key[b]}]",
            "{<|a-><|b->f[1]|>|>}",
        ),
        ("MapAt[f,<|x->g[1]|>,{1,0}]", "<|x->f[g][1]|>"),
        ("MapAt[f,<|x->1|>,{1,0}]", "<|x->1|>"),
        ("MapAt[f,<|x->1|>,0]", "f[Association][x->1]"),
        ("MapAt[f,<|x->1|>,{}]", "f[<|x->1|>]"),
        ("MapAt[f,<|x->1|>,{{1},{Key[absent]}}]", "<|x->f[1]|>"),
        ("MapAt[f,<|a->{1}|>,{{1,Key[absent]},1}]", "<|a->{1}|>"),
        ("MapAt[f,<|a->{1}|>,{{},1}]", "<|a->{1}|>"),
        ("MapAt[f,<|a->1|>,{All,1}]", "<|a->1|>"),
        ("MapAt[f,<|a->1|>,Span[1,1,0]]", "<|a->1|>"),
        ("MapAt[f,<||>,All]", "<||>"),
        (
            "MapAt[f,Other`Association[x->1],1]",
            "Other`Association[f[x->1]]",
        ),
    ]);
}

fn association_visits() {
    map_cases(&[
        (
            "n=0; src=<|a->1,b->2|>; r=MapAt[Function[hit[++n,#]],src,{{Span[2,1,-1]},{Key[b]},{1}}]; {r,n,src}",
            "{<|a->hit[4,hit[2,1]],b->hit[3,hit[1,2]]|>,4,<|a->1,b->2|>}",
        ),
        (
            "n=0; r=MapAt[f,<|a:>n++,b->2|>,All]; {r,n}",
            "{<|a:>f[n++],b->f[2]|>,0}",
        ),
        (
            "n=0; r=MapAt[f,<|a:>g[n++]|>,{1,1}]; {r,n}",
            "{<|a:>g[f[n++]]|>,0}",
        ),
        (
            "n=0; r=MapAt[f,<|a:>n++|>,1]; {n,r[[1]],r[[1]],n}",
            "{0,f[0],f[1],2}",
        ),
        (
            "n=0; r=MapAt[f,<|a:>n++|>,Key[a]]; {r,n}",
            "{<|a:>f[0]|>,1}",
        ),
        (
            "n=0; r=MapAt[f,<|a:>n++,b:>n++|>,{{Key[b]},{1}}]; {r,n}",
            "{<|a:>f[n++],b:>f[0]|>,1}",
        ),
        (
            "n=0; r=MapAt[f,<|a:><|b->n++|>|>,{Key[a],1}]; {r,n}",
            "{<|a:><|b->f[n++]|>|>,0}",
        ),
        (
            "MapAt[f,Hold[Association[{a->1,b:>2,a->3}]],{1,All}]",
            "Hold[<|a->f[3],b:>f[2]|>]",
        ),
        (
            "MapAt[f,Hold[Association[Association[a->1,b->2]]],{1,-2}]",
            "Hold[<|a->f[1],b->2|>]",
        ),
        (
            "MapAt[f,Hold[Association[{a->1,b->2}]],{1,2}]",
            "Hold[<|a->1,b->f[2]|>]",
        ),
        (
            "MapAt[f,Hold[Association[{a->1,b->2}]],{1,All,2}]",
            "Hold[Association[{a->1,b->2}]]",
        ),
        (
            "MapAt[f,Hold[Association[{a->1,bad},c->2]],{1,All}]",
            "Hold[Association[f[{a->1,bad}],f[c->2]]]",
        ),
        (
            "MapAt[f,Hold[Association[{a->1,b->2,a:>3}]],{{1,Key[a]},{1,1}}]",
            "Hold[<|a:>f[f[3]],b->2|>]",
        ),
        (
            "MapAt[f,Hold[Association[{a->1,b:>2}]],{1,Key[a]}]",
            "Hold[Association[{a->1,f[b:>2]}]]",
        ),
        (
            "MapAt[f,Hold[Association[a->1,b->2,a:>3]],{{1,Key[a]},{1,Span[2,1]}}]",
            "Hold[Association[a->f[1],b->2,a:>3]]",
        ),
        // Key[a] resolves g[1] for planning. Its physical [1, 2] slot
        // instead contains a different Association in this held bundle.
        (
            "MapAt[f,Hold[Association[{a->g[1],Association[b->2]}]],{1,Key[a],1}]",
            "Hold[Association[{a->g[1],Association[f[b->2]]}]]",
        ),
        (
            "MapAt[f,Hold[Association[{a->g[1],Association[b:>n++]}]],{1,Key[a],1}]",
            "Hold[Association[{a->g[1],Association[f[b:>n++]]}]]",
        ),
        (
            "MapAt[f,Hold[Association[{a->g[1],Association[b->2]}]],{{1,Key[a],1},{1,Span[2,1]}}]",
            "Hold[Association[{a->g[1],Association[f[b->2]]}]]",
        ),
        // The original second slot survives as an ordinal. A new bundle
        // with one physical argument can still have two logical entries.
        (
            "change[_Hold]:=Hold[Association[{a->1,b->2}]]; change[2]=7; MapAt[change,{Hold[<|x->3,y->4|>]},{{1},{1,1,2}}]",
            "{Hold[<|a->1,b->7|>]}",
        ),
        // The reverse is possible. Falling inside physical width does
        // not establish a hit after two keys have collapsed into one.
        (
            "shrink[_Hold]:=Hold[Association[t->4,t:>9]]; MapAt[shrink,{Hold[<|x->3,y->4|>]},{{1},{1,1,-1}}]",
            "{Hold[Association[t->4,t:>9]]}",
        ),
        (
            "n=0; r=MapAt[f,<|a:>n++,b:>n++|>,{{Key[b],1},0}]; {r,n}",
            "{<|a:>f[Increment][n],b:>f[Increment][n]|>,0}",
        ),
        // Re-read the owner after a head change or an earlier ancestor edit.
        ("MapAt[f,<|x->1|>,{{0},{1}}]", "f[Association][f[x->1]]"),
        (
            "m[g]=Association; m[1]=9; MapAt[m,Hold[g[{a->1,b->2}]],{{1,0},{1,1}}]",
            "Hold[<|a->9,b->2|>]",
        ),
        (
            "repair[bad]=Rule[x,8]; repair[8]=9; MapAt[repair,Hold[Association[bad,b->2]],{{1,1},{1,1}}]",
            "Hold[<|x->9,b->2|>]",
        ),
        (
            "pick[g[1]]=<|j->2|>; pick[2]=9; MapAt[pick,<|a->g[1],b->2|>,{{Key[a]},{1,1}}]",
            "<|a-><|j->9|>,b->2|>",
        ),
        (
            "pick[g[1]]=<|j->2|>; pick[2]=9; MapAt[pick,<|a->g[1],b->2|>,{{Key[a]},{Key[a],1}}]",
            "<|a-><|j->9|>,b->2|>",
        ),
        (
            "n=0; grow[g[1]]=<|j:>n++|>;
             r=MapAt[grow,<|a->g[1],b->2|>,{{Key[a]},{Key[a],1}}]; {r,n}",
            "{<|a-><|j:>grow[n++]|>,b->2|>,0}",
        ),
        (
            "n=0; grow[g[1]]=<|j:>n++|>;
             r=MapAt[grow,<|a->g[1],b->2|>,{{Key[a]},{Key[a],1},{2}}]; {r,n}",
            "{<|a-><|j:>grow[n++]|>,b->grow[2]|>,0}",
        ),
        (
            "n=0; swap[_Hold]:=Hold[Association[{p->3,q:>n++,p->5}]];
             r=MapAt[swap,{Hold[<|x->1,y->2,z->3|>]},{{1},{1,1,2},{1,1,-1}}]; {r,n}",
            "{{Hold[<|p->5,q:>swap[n++]|>]},0}",
        ),
    ]);
}

fn association_diagnostics() {
    for name in ["MapAt", "NativeMapAt"] {
        let mut s = map_session();
        for (source, expected, part) in [
            (
                "MapAt[f,<|x->1,y->2|>,{1,2}]",
                "<|x->1,y->2|>",
                "Part 2 of 1 does not exist.",
            ),
            (
                "MapAt[f,<|x->1|>,{1,0,-2}]",
                "<|x->1|>",
                "Part -2 of Integer does not exist.",
            ),
            (
                "MapAt[f,<|x->{1}|>,{1,-2}]",
                "<|x->{1}|>",
                "Part -2 of List[1] does not exist.",
            ),
            (
                "n=0; r=MapAt[Function[n++],<|x->1|>,{{1},{1,-1},{-3}}]; {r,n}",
                "{<|x->1|>,0}",
                "Part -1 of 1 does not exist.",
            ),
            (
                "MapAt[f,Hold[Association[a->1,a->2]],{1,2}]",
                "Hold[Association[a->1,a->2]]",
                "Part 2 of Association[Rule[a, 1], Rule[a, 2]] does not exist.",
            ),
        ] {
            let input = source.replace("MapAt", name);
            let result = s.eval_request(&input).unwrap();
            assert_eq!(result.value, s.lower_text(expected).unwrap(), "{input}");
            assert_eq!(result.messages.len(), 1, "{input}");
            let msg = &result.messages[0];
            assert_eq!(
                (&*msg.symbol, &*msg.tag, &*msg.text),
                ("MapAt", "partw", part),
                "{input}"
            );
        }
    }
}

fn association_invalid_forms() {
    let mut s = core_session();
    for input in [
        "MapAt[f,<|a->1|>,Other`Key[a]]",
        "MapAt[f,<|a->1|>,Span[x]]",
        "MapAt[f,<|a->1|>,{{{1}}}]",
    ] {
        let result = s.eval_request(input).unwrap();
        assert_eq!(result.value, s.lower_text(input).unwrap(), "{input}");
        assert_eq!(result.messages.len(), 1, "{input}");
        let msg = &result.messages[0];
        assert_eq!((&*msg.symbol, &*msg.tag), ("MapAt", "argform"));
    }
}

fn association_storage() {
    use rum_core::{Expr, SharedArgs, SharedExpr};
    use rum_runtime::kernel_api::{EvalError, system_expr};
    fn call(expr: &Expr) -> (&SharedExpr, &SharedArgs) {
        let Expr::Call { head, args } = expr else {
            panic!("expected a call, got {expr}");
        };
        (head, args)
    }
    fn shared(a: &Expr, b: &Expr) {
        assert!(SharedExpr::ptr_eq(call(a).0, call(b).0));
        assert!(SharedArgs::ptr_eq(call(a).1, call(b).1));
    }

    // Compare the actual resolved owner. Re-evaluating a literal could
    // allocate a new owner even before the handler sees its arguments.
    let mut s = core_session();
    let old = s.lower_text("<|key[x]->{g[1],2},y:>h[3]|>").unwrap();
    let run = |s: &mut Session, pos: &str| {
        let args = SharedArgs::new(vec![
            s.lower_text("f").unwrap(),
            old.clone(),
            s.lower_text(pos).unwrap(),
        ]);
        crate::functional_ops::eval_map_at(s, &system_expr("MapAt"), &args)
    };
    let new = run(&mut s, "{1,2}").unwrap();
    assert_eq!(
        new,
        s.lower_text("<|key[x]->{g[1],f[2]},y:>h[3]|>").unwrap()
    );
    let (before, after) = (call(&old).1, call(&new).1);
    shared(&before[1], &after[1]);
    assert!(SharedExpr::ptr_eq(call(&before[0]).0, call(&after[0]).0));
    let (a, b) = (call(&before[0]).1, call(&after[0]).1);
    shared(&a[0], &b[0]);
    shared(&call(&a[1]).1[0], &call(&b[1]).1[0]);
    shared(&old, &run(&mut s, "{1,3}").unwrap());
    assert_eq!(s.take_messages()[0].tag, "partw");

    // Detaching the owner, selected rule and nested List takes six slots.
    s.set_generated_element_limit(5);
    assert!(matches!(
        run(&mut s, "{1,2}"),
        Err(EvalError::GeneratedElementLimitExceeded { limit: 5 })
    ));
    s.set_generated_element_limit(6);
    assert_eq!(run(&mut s, "{1,2}").unwrap(), new);
}

// Observe only the cursor, without raw caller arguments masking lost roots.
fn map_at_cursor_roots() {
    use rum_core::{Expr, Symbol};
    use rum_runtime::kernel_api::FrameRootVisitor;
    use rum_runtime::kernel_api::vm_reconstruct::library::Next;

    #[derive(Default)]
    struct Roots(Vec<Expr>, Vec<(usize, usize)>);
    impl FrameRootVisitor for Roots {
        fn visit_expr(&mut self, expr: &Expr) {
            self.0.push(expr.clone());
        }
        fn visit_symbol(&mut self, _: &Symbol) {}
        fn visit_vm_capacity(&mut self, slots: usize, width: usize) {
            self.1.push((slots, width));
        }
    }

    let mut s = map_session();
    let args = vec![
        s.lower_text("f").unwrap(),
        s.lower_text("<|a->1,b:>n++,c->3|>").unwrap(),
        s.lower_text("All").unwrap(),
    ];
    let mut step = crate::functional_ops::targeted_map::vm::start(
        &mut s,
        Symbol::system("MapAt"),
        args.into(),
    )
    .unwrap();
    for (expected, owner, answer) in [
        ("f[1]", "<|a->1,b:>n++,c->3|>", "left"),
        ("f[3]", "<|a->left,b:>f[n++],c->3|>", "right"),
    ] {
        for _ in 0..3 {
            let Next::Run(cursor) = step else { break };
            step = cursor.advance(&mut s, None).unwrap();
        }
        let Next::Call(call, cursor) = step else {
            panic!("expected {expected}");
        };
        assert_eq!(call, s.lower_text(expected).unwrap());
        let mut roots = Roots::default();
        cursor.trace_roots(&mut roots);
        cursor.visit_capacity(&mut roots);
        assert_eq!(
            roots.0,
            [s.lower_text("f").unwrap(), s.lower_text(owner).unwrap()]
        );
        assert_eq!(roots.1.len(), 4);
        assert!(roots.1[0].0 >= 3);
        assert_eq!(
            roots.1[0].1,
            size_of::<rum_runtime::kernel_api::MapAtPath>()
        );
        assert_eq!(roots.1[1..], [(1, size_of::<isize>()); 3]);
        let answer = s.lower_text(answer).unwrap();
        step = cursor.advance(&mut s, Some(answer)).unwrap();
    }
    assert!(
        matches!(step, Next::Done(value) if value == s.lower_text("<|a->left,b:>f[n++],c->right|>").unwrap())
    );
}
