use super::{Run, exercise};

const BAD: &str = "Part[List[1], 3]";
const EMPTY: &str = "First[List[]]";
const QUIET: &[&str] = &[];
const PART: &[&str] = &["Part::partw"];
const FIRST: &[&str] = &["First::nofirst"];

impl Run<'_> {
    pub(super) fn check(
        &self,
        source: &str,
        result: &str,
        calls: (u64, u64),
        messages: &[&str],
        prints: &[&str],
    ) {
        let mut s = self.session();
        let done = s.eval_request(source).unwrap();
        assert_eq!(done.termination, None, "{source}");
        assert_eq!(done.value.to_string(), result, "{source}");
        let actual = done
            .messages
            .iter()
            .map(|m| format!("{}::{}", m.symbol, m.tag))
            .collect::<Vec<_>>();
        assert_eq!(actual, messages, "{source}");
        assert_eq!(done.prints, prints, "{source}");
        self.finished(source, calls.0, calls.1);
    }
}

#[test]
fn settled_selection_producers() {
    exercise("dispatch::settled_selection_producers", |run| {
        for (source, value, messages) in [
            ("First[{}]", EMPTY, FIRST),
            ("First[LazyTake[LazyRange[],0]]", EMPTY, FIRST),
            ("First[LazyTable[i,{i,1,0}]]", EMPTY, FIRST),
            ("LazyTake[LazyRange[1,1],2][[3]]", EMPTY, FIRST),
            ("Quiet[LazyTake[LazyRange[],1][[3]]]", EMPTY, QUIET),
            ("Quiet[First[{}]]", EMPTY, QUIET),
            ("Quiet[First[LazyTake[LazyRange[],0]]]", EMPTY, QUIET),
            ("Quiet[First[]]", "First[]", QUIET),
            ("Quiet[First[42]]", "First[42]", QUIET),
            ("First[{7},Print[99]]", "7", QUIET),
            ("First[LazyRange[],Print[99]]", "1", QUIET),
        ] {
            run.check(source, value, (0, 1), messages, &[]);
        }
        run.check(
            "First[LazySelect[Function[z,(Print[z];False)],LazyTake[LazyRange[],1]]]",
            EMPTY,
            (0, 1),
            FIRST,
            &["1"],
        );
        for (source, value, messages) in [
            ("Part[{1},3]", BAD, PART),
            ("Part[{1},1+2]", BAD, PART),
            ("x={1}[[3]];5", "5", PART),
            ("Quiet[Part[{1},3]]", BAD, QUIET),
            ("Quiet[Part[{1},3],Part::partw]", BAD, QUIET),
            ("Quiet[Part[{1},3],First::nofirst]", BAD, PART),
            ("Check[Part[{1},3],99,First::nofirst]", BAD, PART),
            ("Off[Part::partw];Part[{1},3]", BAD, QUIET),
            (
                "{Quiet[Part[{1},3]],42}",
                "List[Part[List[1], 3], 42]",
                QUIET,
            ),
            (
                "Off[Part::partw];{Part[{1},3],42}",
                "List[Part[List[1], 3], 42]",
                QUIET,
            ),
            ("Quiet[Part[]]", "Part[]", QUIET),
            (
                "Part[{1},Span[UpTo[-1]]]",
                "Part[List[1], Span[UpTo[-1]]]",
                &["UpTo::innf", "Part::span"],
            ),
        ] {
            run.check(source, value, (1, 0), messages, &[]);
        }
        run.check(
            "Part[{1},Span[a]];Part[{1},Span[a]];5",
            "5",
            (2, 0),
            &["Part::span"],
            &[],
        );
        run.check("Quiet[Part[{1},(Print[7];3)]]", BAD, (1, 0), QUIET, &["7"]);
        run.check(
            "Hold[Part[{1},3]]",
            "Hold[Part[List[1], 3]]",
            (0, 0),
            QUIET,
            &[],
        );
    });
}

#[test]
fn settled_selection_independent_demands() {
    exercise("dispatch::settled_selection_independent_demands", |run| {
        for (source, calls, messages) in [
            ("{Quiet[{1}[[3]]],{1}[[3]]};5", 2, 1),
            ("{Quiet[{1}[[3]]],Quiet[{1}[[3]]]};5", 2, 0),
            ("{Quiet[{1}[[3]]],{1}[[3]],Quiet[{1}[[3]]]};5", 3, 1),
            ("{{1}[[3]],{1}[[3]]};5", 2, 2),
            ("Quiet[{1}[[3]]];{1}[[3]];5", 2, 1),
            ("x=Quiet[{1}[[3]]];x;5", 2, 1),
            ("x=Quiet[{1}[[3]]];x;x;5", 3, 2),
            ("x:=Quiet[{1}[[3]]];x;x;5", 2, 0),
            ("Quiet[x={1}[[3]]];Quiet[x];5", 2, 0),
            ("x={1}[[3]];x;5", 2, 2),
            ("Off[Part::partw];{1}[[3]];On[Part::partw];{1}[[3]];5", 2, 1),
        ] {
            run.check(source, "5", (calls, 0), &vec!["Part::partw"; messages], &[]);
        }
    });
}

#[test]
fn settled_selection_dependencies() {
    exercise("dispatch::settled_selection_dependencies", |run| {
        for (source, answer, calls, messages) in [
            ("{Quiet[{1}[[idx]]],idx=1}", "List[1, 1]", 2, QUIET),
            (
                "{Quiet[{1}[[idx]]],idx=2}",
                "List[Part[List[1], 2], 2]",
                2,
                PART,
            ),
            (
                "{Quiet[{1}[[3]]],unrelated=2}",
                "List[Part[List[1], 3], 2]",
                1,
                QUIET,
            ),
            (
                "{Quiet[Part[{1},idx]],unrelated=2}",
                "List[Part[List[1], idx], 2]",
                1,
                QUIET,
            ),
            ("{Quiet[Part[{1},f[]]],f[]=1}", "List[1, 1]", 2, QUIET),
            ("{Quiet[f[][[1]]],f[]:={42}}", "List[42, Null]", 2, QUIET),
            (
                "{Quiet[Part[{1},f[a]]],f[x_Integer]:=1}",
                "List[Part[List[1], f[a]], Null]",
                1,
                QUIET,
            ),
            (
                "{Quiet[Part[{1},f[a]]],a/:f[a]:=1}",
                "List[1, Null]",
                2,
                QUIET,
            ),
            (
                "{Quiet[Part[{1},f[a]]],a/:g[a]:=1}",
                "List[Part[List[1], f[a]], Null]",
                1,
                QUIET,
            ),
            (
                "f[x_]/;ready[]:=1;ready[]:=ok;{Quiet[Part[{1},f[a]]],ok=True}",
                "List[1, True]",
                2,
                QUIET,
            ),
            (
                "f[x_]/;ok:=1;{Quiet[Part[{1},f[a]]],other=True}",
                "List[Part[List[1], f[a]], True]",
                1,
                QUIET,
            ),
            ("idx=1;Block[{idx},Quiet[Part[{1},idx]]]", "1", 2, QUIET),
        ] {
            run.check(source, answer, (calls, 0), messages, &[]);
        }
        run.check(
            "{Quiet[{1}[[idx]]],(idx=1;Print[7];0)}",
            "List[1, 0]",
            (2, 0),
            QUIET,
            &["7"],
        );
        run.check(
            "{Quiet[First[idx]],idx={7}}",
            "List[7, List[7]]",
            (0, 2),
            QUIET,
            &[],
        );
    });
}

#[test]
fn settled_selection_binding_origins() {
    exercise("dispatch::settled_selection_binding_origins", |run| {
        let pair = "List[Part[List[1], 3], Part[List[1], 3]]";
        for (source, answer, calls, messages) in [
            ("id[x_]:=x;id[Quiet[{1}[[3]]]]", BAD, 1, QUIET),
            ("id[x_]:=x;Quiet[id[{1}[[3]]]]", BAD, 1, QUIET),
            ("twice[x_]:={x,x};twice[Quiet[{1}[[3]]]]", pair, 1, QUIET),
            ("twice[x_]={x,x};twice[Quiet[{1}[[3]]]]", pair, 1, QUIET),
            (
                "both[x_]:={Hold[x],x,x};both[Quiet[{1}[[3]]]]",
                "List[Hold[Part[List[1], 3]], Part[List[1], 3], Part[List[1], 3]]",
                1,
                QUIET,
            ),
            (
                "both[x_]:={x,Part[{1},3],Hold[x]};both[Quiet[{1}[[3]]]]",
                "List[Part[List[1], 3], Part[List[1], 3], Hold[Part[List[1], 3]]]",
                2,
                PART,
            ),
            (
                "dup[x_]:={Part[{1},x],Part[{1},x]};dup[3]",
                pair,
                2,
                &["Part::partw", "Part::partw"],
            ),
            ("fresh[x_]:=Part[x,3];fresh[{1}]", BAD, 1, PART),
            ("({#,#}&)[Quiet[Part[{1},3]]]", pair, 1, QUIET),
            ("First[{Quiet[Part[{1},3]]}]", BAD, 1, QUIET),
            ("Part[{Quiet[Part[{1},3]]},1]", BAD, 2, QUIET),
            (
                "Catch[Throw[Quiet[Part[{1},3]],tag],_,Function[{v,t},{v,t,v}]]",
                "List[Part[List[1], 3], tag, Part[List[1], 3]]",
                1,
                QUIET,
            ),
            ("id[x_]:=Return[x];id[Quiet[Part[{1},3]]]", BAD, 1, QUIET),
        ] {
            run.check(
                source,
                answer,
                (calls, u64::from(source.starts_with("First["))),
                messages,
                &[],
            );
        }
    });
}

#[test]
fn settled_selection_observers() {
    exercise("dispatch::settled_selection_observers", |run| {
        for (source, answer) in [
            ("Check[Quiet[{1}[[3]]],Print[99]]", BAD),
            (
                r#"Enclose[ConfirmQuiet[Quiet[{1}[[3]]]],"HeldMessage"]"#,
                BAD,
            ),
            (
                r#"Enclose[ConfirmQuiet[{1}[[3]]],"HeldMessage"]"#,
                "Hold[Part::partw]",
            ),
            (r#"EvaluationData[Quiet[{1}[[3]]],"Messages"]"#, "List[]"),
            (
                r#"EvaluationData[{Quiet[{1}[[3]]],42},"Messages"]"#,
                "List[]",
            ),
            (
                r#"EvaluationData[{1}[[3]],"Messages"]"#,
                "List[Part::partw]",
            ),
            (r#"EvaluationData[{1}[[3]],"Result"]"#, BAD),
            (
                r#"EvaluationData[{1}[[3]],{"Result","Messages"}]"#,
                r#"Association[Rule["Result", Part[List[1], 3]], Rule["Messages", List[Part::partw]]]"#,
            ),
            (r#"EvaluationData[Quiet[Part[{1},3]]]["Result"]"#, BAD),
            (
                r#"r=TestReport[{TestCreate[Quiet[{1}[[3]]];7,7]}];Map[Function[t,{t["ActualOutput"],t["ActualMessages"],t["Success"]}],r["TestResults"]]"#,
                "List[List[7, List[], True]]",
            ),
            ("Quiet[{1}[[3]]];$MessageList", "List[]"),
        ] {
            run.check(source, answer, (1, 0), QUIET, &[]);
        }
        run.check(
            "Quiet[Check[{1}[[3]],(Print[7];9)]]",
            "9",
            (1, 0),
            QUIET,
            &["7"],
        );
        run.check(
            "Check[Part[{1},3],Quiet[Part[{1},3]]]",
            BAD,
            (2, 0),
            PART,
            &[],
        );
        run.check(
            r#"Enclose[ConfirmQuiet[First[f[]]],"HeldMessage"]"#,
            "Hold[First::nofirst]",
            (0, 1),
            QUIET,
            &[],
        );
        run.check("First[{},Part[{1},3]]", BAD, (1, 1), PART, &[]);
    });
}

#[test]
fn settled_selection_transfers_do_not_reuse_discarded_slots() {
    exercise(
        "dispatch::settled_selection_transfers_do_not_reuse_discarded_slots",
        |run| {
            run.check(
                "Catch[WithCleanup[Throw[Quiet[Part[{1},3]]],Print[7]]]",
                BAD,
                (1, 0),
                QUIET,
                &["7"],
            );
            run.check(
                "Catch[{Quiet[Part[{1},3]],Throw[5]}];Part[{1},3]",
                BAD,
                (2, 0),
                PART,
                &[],
            );
            run.check(
                "Catch[Throw[Quiet[Part[{1},3]],tag],_,Function[{v,t},42]];Part[{1},3]",
                BAD,
                (2, 0),
                PART,
                &[],
            );
            run.check(
                "Quiet[Part[{1},3]];CheckAbort[Abort[],Quiet[Part[{1},3]]]",
                BAD,
                (2, 0),
                QUIET,
                &[],
            );
            run.check("Catch[First[{},Throw[5]]]", "5", (0, 1), QUIET, &[]);
            run.check("First[{1},Throw[5]]", "1", (0, 1), QUIET, &[]);
        },
    );
}

#[test]
fn settled_selection_arity_and_switches() {
    exercise("dispatch::settled_selection_arity_and_switches", |run| {
        for (source, answer) in [
            ("First[]", "First[]"),
            ("First[{},4,5]", "First[List[], 4, 5]"),
            (
                "First[LazyRange[],4,5]",
                "First[LazyList[LazyRange[1, 1]], 4, 5]",
            ),
            (
                "First[LazyTake[LazyRange[],0],Print[99],Print[77]]",
                "First[LazyList[LazyTake[LazyRange[1, 1], 0]], Print[99], Print[77]]",
            ),
        ] {
            run.check(source, answer, (0, 1), &["First::argtu"], &[]);
        }
        run.check("Part[]", "Part[]", (1, 0), &["Part::argm"], &[]);
        for (source, messages) in [
            (
                "Off[First::nofirst];{First[LazyTake[LazyRange[],0]]}",
                QUIET,
            ),
            ("{Off[First::nofirst];First[{}]}", QUIET),
            ("{Quiet[First[{}],First::nofirst]}", QUIET),
            ("{Quiet[First[{}],Part::partw]}", FIRST),
        ] {
            run.check(source, "List[First[List[]]]", (0, 1), messages, &[]);
        }
        for (source, messages) in [
            ("{Quiet[Part[{1},3],First::nofirst]}", PART),
            ("{Quiet[Part[{1},3],Part::partw]}", QUIET),
        ] {
            run.check(source, "List[Part[List[1], 3]]", (1, 0), messages, &[]);
        }
        run.check(
            "{Quiet[LazyTake[LazyRange[],1][[3]]],First[{}]}",
            "List[First[List[]], First[List[]]]",
            (0, 2),
            FIRST,
            &[],
        );
    });
}
