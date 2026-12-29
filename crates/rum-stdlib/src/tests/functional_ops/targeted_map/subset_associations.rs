use super::{Session, core_session};
use rum_runtime::BuiltinSpec;

mod requests;

const ROUTES: [&str; 2] = ["SubsetMap", "NativeSubset"];

fn installed(name: &'static str) -> Session {
    let mut s = core_session();
    if name == "NativeSubset" {
        // A separate binding reaches the native handler instead of the VM cursor.
        let spec = *s
            .registered_builtin_specs()
            .find(|spec| spec.name == "SubsetMap")
            .unwrap();
        s.register_builtin(BuiltinSpec::ordinary(
            name,
            "native SubsetMap",
            spec.handler.unwrap(),
            spec.memory_growth,
        ));
    }
    s
}

fn check(s: &mut Session, source: &str, expected: &str) {
    let r = s.eval_request(source).unwrap();
    assert!(r.messages.is_empty(), "{source}: {:?}", r.messages);
    assert_eq!(r.value, s.lower_text(expected).unwrap(), "{source}");
}

#[test]
fn reverse_moves_values_and_keeps_keys_in_insertion_order() {
    let mut s = core_session();
    for spec in [
        "All",
        "{1,2}",
        "{1,-1}",
        "{{1},{2}}",
        "{Key[x],Key[y]}",
        "{Key[x],2}",
    ] {
        check(
            &mut s,
            &format!("SubsetMap[Reverse,<|x->1,y->2|>,{spec}]"),
            "<|x->2,y->1|>",
        );
    }
    check(
        &mut s,
        "SubsetMap[Reverse,{1,2}][<|x->1,y->2|>]",
        "<|x->2,y->1|>",
    );
    check(
        &mut s,
        r#"SubsetMap[Reverse,<|"x"->1,"y"->2|>,{"x",-1}]"#,
        r#"<|"x"->2,"y"->1|>"#,
    );
}

#[test]
fn one_callback_receives_only_the_values_in_selector_order() {
    let mut s = core_session();
    check(
        &mut s,
        "n=0; v=SubsetMap[Function[(n++; seen=#; {8,9})],<|x->1,y->2,z->3|>,Span[-1,1,-2]];
         {seen,n,v}",
        "{{3,1},1,<|x->9,y->2,z->8|>}",
    );
    check(
        &mut s,
        "SubsetMap[Function[{hit[First[#]]}],<|x->1,y->2|>,-1]",
        "<|x->1,y->hit[2]|>",
    );
    check(
        &mut s,
        "SubsetMap[Reverse,<|x->{1,2},y->{3,4}|>,{{{1,2},-1}}]",
        "<|x->{1,4},y->{3,2}|>",
    );
    check(
        &mut s,
        "SubsetMap[Reverse,<|x-><|p->1,q->2|>,y->{3,4}|>,{{1,Key[q]},{-1,-2}}]",
        "<|x-><|p->1,q->3|>,y->{2,4}|>",
    );
    check(
        &mut s,
        "a=<|p->1,q->2|>; alias=a; {SubsetMap[Reverse,g[a,a],{{1,1},{2,-1}}],alias}",
        "{g[<|p->2,q->2|>,<|p->1,q->1|>],<|p->1,q->2|>}",
    );
}

#[test]
fn callbacks_receive_a_list_under_their_own_attributes() {
    for name in ROUTES {
        let mut s = installed(name);
        s.eval_text(
            "strict[v_List]:=Reverse[v]; SetAttributes[keep,HoldAll]; keep[v_List]:=Hold[v]",
        )
        .unwrap();
        for spec in ["All", "{Key[x],Key[y]}", "{Key[x],-1}", "{1,Key[y]}"] {
            check(
                &mut s,
                &format!(
                    "n=0; m=0; r={name}[strict,<|x:>(n++;10),y:>(m++;20)|>,{spec}]; {{r,n,m}}"
                ),
                "{<|x:>20,y:>10|>,1,1}",
            );
        }
        for spec in ["Key[x]", "1"] {
            check(
                &mut s,
                &format!("n=0; r={name}[strict,<|x:>(n++;11),y:>22|>,{spec}]; {{r,n}}"),
                "{<|x:>11,y:>22|>,1}",
            );
            check(
                &mut s,
                &format!("n=0; r={name}[keep,<|x:>(n++;11),y:>22|>,{spec}]; {{r,n}}"),
                "{<|x:>{(n++;11)},y:>22|>,0}",
            );
        }
        check(
            &mut s,
            &format!("{name}[Reverse,<|x:>Sequence[1,2],y:>Nothing|>,All]"),
            "<|x:>2,y:>1|>",
        );
        let mismatch = format!("{name}[Reverse,<|x:>Sequence[1,2],y:>3|>,All]");
        check(&mut s, &mismatch, &mismatch);
    }
}

#[test]
fn rule_heads_stay_with_their_keys_and_unselected_delays_stay_inert() {
    let mut s = core_session();
    check(
        &mut s,
        r#"SubsetMap[Reverse,<|x->1,y:>2,z:>InputString["never"],x->3|>,{1,2}]"#,
        r#"<|x->2,y:>3,z:>InputString["never"]|>"#,
    );
    check(
        &mut s,
        "n=0; r=SubsetMap[Reverse,<|x:>g[(n++;10),12],y:>20|>,{{1,1},{Key[y]}}]; {r,n}",
        "{<|x:>g[20,12],y:>10|>,1}",
    );
}

#[test]
fn held_bundles_expand_and_duplicates_keep_the_first_slot_and_last_rule() {
    let mut s = core_session();
    for owner in [
        "Association[x->1,y->2,x:>3]",
        "Association[{x->1,{y->2},x:>3}]",
        "Association[Association[x->1,y->2,x:>3]]",
    ] {
        for spec in ["{{1,All}}", "{{1,2},{1,-2}}", "{{1,Key[x]},{1,-1}}"] {
            check(
                &mut s,
                &format!("SubsetMap[Reverse,Hold[{owner},Association[{{x->4}}]],{spec}]"),
                "Hold[<|x:>2,y->3|>,Association[{x->4}]]",
            );
        }
    }
    check(
        &mut s,
        "SubsetMap[Reverse,Hold[Association[x->4,y:>5,x->6],Association[{p->20,q->30,p->40}]],
                   {{1,Key[x]},{2,-1}}]",
        "Hold[<|x->30,y:>5|>,<|p->40,q->6|>]",
    );
    check(
        &mut s,
        "SubsetMap[Reverse,Hold[Association[{x->Association[{p->1,q->2}],y->Association[{p->3,q->4}]}]],{{1,All,All}}]",
        "Hold[<|x-><|p->4,q->3|>,y-><|p->2,q->1|>|>]",
    );
    let mismatch = "SubsetMap[Function[{8,9}],Hold[Association[{x->1,y:>2,x->3}]],{{1,1}}]";
    check(&mut s, mismatch, mismatch);
}

#[test]
fn aliases_and_untouched_rules_keep_their_storage() {
    use rum_core::{Expr, SharedArgs};
    use rum_runtime::kernel_api::system_expr;

    fn args(value: &Expr) -> &SharedArgs {
        let Expr::Call { args, .. } = value else {
            panic!("expected a call, got {value}");
        };
        args
    }

    for name in ROUTES {
        let mut s = installed(name);
        let a = s
            .lower_text("Association[{k->old,f[1]->{v[2],3},k:>{4,5},z->6}]")
            .unwrap();
        let owner = Expr::call(system_expr("HoldComplete"), vec![a.clone(), a.clone()]);
        let path = s.lower_text("{{1,1,1},{1,Key[f[1]],2}}").unwrap();
        let call = Expr::call(
            system_expr(name),
            vec![system_expr("Reverse"), owner.clone(), path],
        );
        let result = s.evaluate(call).unwrap();
        assert!(s.take_messages().is_empty());
        assert_eq!(
            args(&result)[0],
            s.lower_text("<|k:>{3,5},f[1]->{v[2],4},z->6|>").unwrap()
        );
        let original = args(&args(&a)[0]);
        let changed = args(&args(&result)[0]);
        assert!(SharedArgs::ptr_eq(args(&a), args(&args(&result)[1])));
        assert!(!SharedArgs::ptr_eq(args(&owner), args(&result)));
        assert!(!SharedArgs::ptr_eq(args(&original[2]), args(&changed[0])));
        let before = args(&original[1]);
        let after = args(&changed[1]);
        assert!(!SharedArgs::ptr_eq(before, after));
        assert!(!SharedArgs::ptr_eq(args(&before[1]), args(&after[1])));
        assert!(SharedArgs::ptr_eq(args(&before[0]), args(&after[0])));
        assert!(SharedArgs::ptr_eq(
            args(&args(&before[1])[0]),
            args(&args(&after[1])[0])
        ));
        assert!(SharedArgs::ptr_eq(args(&original[3]), args(&changed[2])));
    }
}

#[test]
fn ordinary_calls_and_shared_exact_path_consumers_keep_physical_rules() {
    let mut s = core_session();
    for (source, expected) in [
        ("SubsetMap[Reverse,{x->1,y->2},All]", "{y->2,x->1}"),
        ("SubsetMap[Reverse,f[a,b,c,d],{2,4}]", "f[a,d,c,b]"),
        ("SubsetMap[Function[{g}],<|x->1,y->2|>,0]", "g[x->1,y->2]"),
        ("SubsetMap[Reverse,3,0]", "3"),
        (
            "SubsetMap[Reverse,Other`Association[x->1,y->2],All]",
            "Other`Association[y->2,x->1]",
        ),
        (
            "SubsetMap[Reverse,Hold[Association[bad,x->1]],{{1,All}}]",
            "Hold[Association[x->1,bad]]",
        ),
        ("MapAt[f,<|x->1,y->2|>,1]", "Association[f[x->1],y->2]"),
        ("MapAt[f,<|x->1,y->2|>,Key[x]]", "<|x->f[1],y->2|>"),
    ] {
        check(&mut s, source, expected);
    }
    let owner = s.lower_text("<|x->1,y->2|>").unwrap();
    for (spec, path) in [("1", vec![1]), ("Key[x]", vec![1, 2])] {
        let spec = s.lower_text(spec).unwrap();
        assert_eq!(
            rum_runtime::kernel_api::exact_position_paths_from_expr(&owner, &spec),
            Some(vec![path])
        );
    }
    for (name, arg) in [("AssociateTo", "z->9"), ("KeyDropFrom", "q")] {
        let r = s
            .eval_request(&format!("a=<|x-><|q->1|>|>;{name}[a[[1]],{arg}];a"))
            .unwrap();
        assert_eq!(r.value, s.lower_text("<|x-><|q->1|>|>").unwrap());
        assert_eq!(r.messages.len(), 1);
        assert_eq!(r.messages[0].symbol, name);
        assert_eq!(r.messages[0].tag, "invak");
    }
    check(
        &mut s,
        "AssociateTo[a[[Key[x]]],z->9];KeyDropFrom[a[[Key[x]]],q];a",
        "<|x-><|z->9|>|>",
    );
}
