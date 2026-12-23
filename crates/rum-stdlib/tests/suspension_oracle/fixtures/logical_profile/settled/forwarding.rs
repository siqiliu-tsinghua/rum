use super::exercise;

const BAD: &str = "Part[List[1], 3]";
const QUIET: &[&str] = &[];
const PART: &[&str] = &["Part::partw"];

#[test]
fn settled_selection_held_positions() {
    exercise("forwarding::settled_selection_held_positions", |run| {
        let pair = "List[Part[List[1], 3], Part[List[1], 3]]";
        for (source, answer, calls, messages) in [
            (
                "f[x__]:={x};f[Quiet[Part[{1},3]],Part[{1},3]]",
                pair,
                2,
                PART,
            ),
            (
                "f[x__,y_]:={y,Hold[x],x};f[Quiet[Part[{1},3]],2,Quiet[Part[{1},3]]]",
                "List[Part[List[1], 3], Hold[Part[List[1], 3], 2], Part[List[1], 3], 2]",
                2,
                QUIET,
            ),
            (
                "f[x_]:={x,Hold[Evaluate[x]],x};f[Quiet[Part[{1},3]]]",
                "List[Part[List[1], 3], Hold[Part[List[1], 3]], Part[List[1], 3]]",
                1,
                QUIET,
            ),
            (
                "f[x_]:=Function[z,{z,x}][7];f[Quiet[Part[{1},3]]]",
                "List[7, Part[List[1], 3]]",
                1,
                QUIET,
            ),
            (
                "f[x_]:=Function[z,{z,x}][Part[{1},3]];f[Quiet[Part[{1},3]]]",
                pair,
                2,
                PART,
            ),
            (
                "f[x_]:=x[1];f[Quiet[Part[{1},3]]]",
                "Part[List[1], 3][1]",
                1,
                QUIET,
            ),
            (
                "{If[Quiet[Part[{False},i]],1,2],i=1}",
                "List[2, 1]",
                2,
                QUIET,
            ),
            (
                "Which[Quiet[Part[{1},3]],1,True,2]",
                "Which[Part[List[1], 3], 1, True, 2]",
                1,
                QUIET,
            ),
            ("{True&&Quiet[Part[{1},3]],Part[{1},3]}", pair, 2, PART),
            (
                "{Quiet[Part[{1},3]]||Quiet[Part[{1},3]],Part[{1},3]}",
                "List[Or[Part[List[1], 3], Part[List[1], 3]], Part[List[1], 3]]",
                3,
                PART,
            ),
        ] {
            run.check(source, answer, (calls, 0), messages, &[]);
        }
        for (source, calls, messages, prints) in [
            (
                "f[x_]:=First[{},If[True,x,Part[{1},3]]];f[Quiet[Part[{1},3]]]",
                1,
                QUIET,
                &[] as &[&str],
            ),
            (
                "f[x_]:=First[{},If[False,x,Part[{1},3]]];f[Quiet[Part[{1},3]]]",
                2,
                PART,
                &[],
            ),
            (
                "f[x_]:=First[{},(Print[8];x)];f[Quiet[Part[{1},3]]]",
                1,
                QUIET,
                &["8"],
            ),
            (
                "f[x_]:=First[LazyTake[LazyRange[],0],(Print[8];x)];f[Quiet[Part[{1},3]]]",
                1,
                QUIET,
                &["8"],
            ),
        ] {
            run.check(source, BAD, (calls, 1), messages, prints);
        }
    });
}

#[test]
fn settled_selection_lazy_callback() {
    exercise("forwarding::settled_selection_lazy_callback", |run| {
        for source in [
            "First[LazyMap[Function[x,Quiet[Part[{1},3]]],LazyRange[]]]",
            "First[LazyTake[LazyMap[Function[x,Quiet[Part[{1},3]]],LazyRange[]],1]]",
            "First[LazyMap[Function[x,x],LazyMap[Function[x,Quiet[Part[{1},3]]],LazyRange[]]]]",
            "First[LazySelect[Function[x,True],LazyMap[Function[x,Quiet[Part[{1},3]]],LazyRange[]]]]",
        ] {
            run.check(source, BAD, (1, 1), QUIET, &[]);
        }
        // A discarded predicate reply or candidate cannot suppress the default.
        for source in [
            "First[LazySelect[Function[x,Quiet[Part[{1},3]]],LazyTake[LazyRange[],1]],Part[{1},3]]",
            "First[LazySelect[Function[x,False],LazyTake[LazyMap[Function[x,Quiet[Part[{1},3]]],LazyRange[]],1]],Part[{1},3]]",
        ] {
            run.check(source, BAD, (2, 1), PART, &[]);
        }
        run.check(
            "f[x_]:={x,First[LazyRange[],x],x};f[Quiet[Part[{1},3]]]",
            "List[Part[List[1], 3], 1, Part[List[1], 3]]",
            (1, 1),
            QUIET,
            &[],
        );
        let triple = "List[Part[List[1], 3], Part[List[1], 3], Part[List[1], 3]]";
        run.check(
            "f[x_]:={x,First[LazyTake[LazyRange[],0],x],x};f[Quiet[Part[{1},3]]]",
            triple,
            (1, 1),
            QUIET,
            &[],
        );
        run.check(
            "f[x_]:=First[LazyTake[LazyRange[],0],{x,x,Part[{1},3]}];f[Quiet[Part[{1},3]]]",
            triple,
            (2, 1),
            PART,
            &[],
        );
    });
}

#[test]
fn settled_selection_guard_inputs() {
    exercise("forwarding::settled_selection_guard_inputs", |run| {
        for source in [
            "f[x_]/;test[x]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
            "f[x_?test]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
            "f[x_?test]:=1;test[a_]:=ok;{Quiet[Part[{1},f[zz]]],ok=True}",
            "idx:=1/;ok;{Quiet[Part[{1},idx]],ok=True}",
            "f[x__] /; test[x] := 1; {Quiet[Part[{1},f[zz]]],test[zz]=True}",
            "f[x__] /; test[x] := 1; {Quiet[Part[{1},f[zzz,zz]]],test[zzz,zz]=True}",
            "f[x__,y_] /; test[y] := 1; {Quiet[Part[{1},f[xx,yy,zz]]],test[zz]=True}",
            "f[x___,y_] /; test[y] := 1; {Quiet[Part[{1},f[zz]]],test[zz]=True}",
            "f[x_:2] /; test[x] := 1; {Quiet[Part[{1},f[]]],test[2]=True}",
            "f[x_:2] /; test[x] := 1; {Quiet[Part[{1},f[zz]]],test[zz]=True}",
            "f[x_]/; h[x] || h[t]:=1; h[x_]:=test[x];{Quiet[Part[{1},f[zz]]],test[zz]=True}",
            "f[x_]/; h[x] || h[t]:=1; h[x_]:=test[x];{Quiet[Part[{1},f[zz]]],test[t]=True}",
        ] {
            run.check(source, "List[1, True]", (2, 0), QUIET, &[]);
        }
        for source in [
            "f[x_]/;test[x]:=1;{Quiet[Part[{1},f[zz]]],test[xx]=True}",
            "f[x_]/;test[x]:=1;{Quiet[Part[{1},f[zz]]],test[x]=True}",
            "f[x_?test]:=1;{Quiet[Part[{1},f[zz]]],test[xx]=True}",
            "f[x__] /; test[x] := 1; {Quiet[Part[{1},f[zz]]],test[xx]=True}",
            "f[x_]/; h[x] || h[t]:=1; h[x_]:=test[x];{Quiet[Part[{1},f[zz]]],test[uu]=True}",
        ] {
            run.check(
                source,
                "List[Part[List[1], f[zz]], True]",
                (1, 0),
                QUIET,
                &[],
            );
        }
        run.check(
            "f[x_]/;x==ready:=1;{Quiet[Part[{1},f[zz]]],x=zz}",
            "List[Part[List[1], f[zz]], zz]",
            (1, 0),
            QUIET,
            &[],
        );
        run.check(
            "{Quiet[Part[{1},Hold[i]]],i=1}",
            "List[Part[List[1], Hold[i]], 1]",
            (1, 0),
            QUIET,
            &[],
        );
    });
}

#[test]
fn settled_selection_nested_projections() {
    exercise("forwarding::settled_selection_nested_projections", |run| {
        let pair = "List[Part[List[1], 3], Part[List[1], 3]]";
        for (source, answer) in [
            ("Part[{Quiet[Part[{1},3]],Part[{1},3]},All]", pair),
            ("Part[{Quiet[Part[{1},3]],Part[{1},3]},2;;1;;-1]", pair),
            ("Part[{{Quiet[Part[{1},3]],1},{Part[{1},3],2}},All,1]", pair),
            (
                "Part[{Quiet[Part[{1},3]],Part[{1},3]},{1,1,2}]",
                "List[Part[List[1], 3], Part[List[1], 3], Part[List[1], 3]]",
            ),
            (
                r#"Part[<|"a"->Quiet[Part[{1},3]],"b"->Part[{1},3]|>,Key["a"]]"#,
                BAD,
            ),
        ] {
            run.check(source, answer, (3, 0), PART, &[]);
        }
        run.check(
            "{Quiet[Part[{Quiet[Part[{1},3]]},idx]],idx=1}",
            "List[Part[List[1], 3], 1]",
            (3, 0),
            QUIET,
            &[],
        );
        run.check(
            "{Quiet[Part[{Quiet[Part[{1},3]]},idx]],idx=2}",
            "List[Part[List[Part[List[1], 3]], 2], 2]",
            (3, 0),
            PART,
            &[],
        );
        run.check(
            "{Quiet[Part[{First[{}]},idx]],idx=1}",
            "List[First[List[]], 1]",
            (2, 1),
            QUIET,
            &[],
        );
        run.check(
            "{Quiet[Part[{1},Part[{1},idx]]],idx=1}",
            "List[1, 1]",
            (4, 0),
            QUIET,
            &[],
        );
    });
}
