use super::exercise;

const QUIET: &[&str] = &[];
const PART: &[&str] = &["Part::partw"];
const PAIR: &str = "List[Part[List[1], 3], Part[List[1], 3]]";

#[test]
fn settled_selection_retained_children() {
    exercise("children::settled_selection_retained_children", |run| {
        run.check(
            "{Quiet[First[{{1}[[3]],i},Print[77],3]],i=1}",
            "List[First[List[Part[List[1], 3], 1], Print[77], 3], 1]",
            (1, 2),
            &["First::argtu"],
            &[],
        );
        for (source, result, calls, messages) in [
            (
                "Do[Part[{1},1+2],{2}]",
                "Null",
                2,
                &["Part::partw"; 2] as &[&str],
            ),
            ("Do[5;Part[{1},3],{2}]", "Null", 2, &["Part::partw"; 2]),
            ("Do[5;Part[{1},3];6,{2}]", "Null", 2, &["Part::partw"; 2]),
            ("{Not[Not[Quiet[{1}[[3]]]]],{1}[[3]]}", PAIR, 2, PART),
            ("{Last[{1,Quiet[{1}[[3]]]}],{1}[[3]]}", PAIR, 2, PART),
            ("Reverse[{Quiet[{1}[[3]]],{1}[[3]]}]", PAIR, 2, PART),
            ("Sort[{Quiet[{1}[[3]]],{1}[[3]]}]", PAIR, 2, PART),
            (
                "{Quiet[{1}[[3]]],Null} /; True",
                "Condition[List[Part[List[1], 3], Null], True]",
                1,
                QUIET,
            ),
            ("{Not[Quiet[{1}[[i]]]==0],i=1}", "List[True, 1]", 2, QUIET),
            (
                "{Flatten[{{p,{q},Quiet[{1}[[i]]]},{r,Quiet[{1}[[3]]]}}],i=1}",
                "List[List[p, q, 1, r, Part[List[1], 3]], 1]",
                3,
                QUIET,
            ),
            (
                "{Take[{Quiet[{1}[[i]]],Quiet[{1}[[3]]]},-1],i=1}",
                "List[List[Part[List[1], 3]], 1]",
                2,
                QUIET,
            ),
            (
                "{Drop[{Quiet[{1}[[i]]],Quiet[{1}[[3]]]},-1],i=1}",
                "List[List[1], 1]",
                3,
                QUIET,
            ),
            (
                "{Rest[{Quiet[{1}[[3]]],Quiet[{1}[[i]]]}],i=1}",
                "List[List[1], 1]",
                3,
                QUIET,
            ),
            (
                "{Most[{Quiet[{1}[[3]]],Quiet[{1}[[i]]]}],i=1}",
                "List[List[Part[List[1], 3]], 1]",
                2,
                QUIET,
            ),
            (
                "{Append[{a,Quiet[{1}[[i]]]},Quiet[{1}[[3]]]],i=1}",
                "List[List[a, 1, Part[List[1], 3]], 1]",
                3,
                QUIET,
            ),
            (
                "{Prepend[{a,Quiet[{1}[[i]]]},Quiet[{1}[[3]]]],i=1}",
                "List[List[Part[List[1], 3], a, 1], 1]",
                3,
                QUIET,
            ),
            (
                "{Join[{a,Quiet[{1}[[i]]]}, {Quiet[{1}[[3]]]}],i=1}",
                "List[List[a, 1, Part[List[1], 3]], 1]",
                3,
                QUIET,
            ),
        ] {
            run.check(source, result, (calls, 0), messages, &[]);
        }
    });
}

#[test]
fn settled_selection_retained_terms() {
    exercise("children::settled_selection_retained_terms", |run| {
        for (source, result, calls, messages) in [
            (
                "f[x_]:=x+1; f[Quiet[{1}[[3]]]]",
                "Plus[1, Part[List[1], 3]]",
                1,
                QUIET,
            ),
            (
                "f[x_]:=x+x; f[Quiet[{1}[[3]]]]",
                "Times[2, Part[List[1], 3]]",
                1,
                QUIET,
            ),
            (
                "f[x_]:=x*x; f[Quiet[{1}[[3]]]]",
                "Power[Part[List[1], 3], 2]",
                1,
                QUIET,
            ),
            (
                "f[x_]:=2*x+x; f[Quiet[{1}[[3]]]]",
                "Times[3, Part[List[1], 3]]",
                1,
                QUIET,
            ),
            (
                "f[x_]:=3*x-2*x; f[Quiet[{1}[[3]]]]",
                "Part[List[1], 3]",
                1,
                QUIET,
            ),
            (
                "f[x_]:=x+x; {f[Quiet[{1}[[i]]]],i=1}",
                "List[2, 1]",
                2,
                QUIET,
            ),
            (
                "f[x_]:=x+x; {f[Quiet[{1}[[i]]]],i=2}",
                "List[Times[2, Part[List[1], 2]], 2]",
                2,
                PART,
            ),
            (
                "Quiet[{1}[[3]]] + {1}[[3]]",
                "Times[2, Part[List[1], 3]]",
                2,
                PART,
            ),
            (
                "Quiet[{1}[[3]]] + Quiet[{1}[[2]]]",
                "Plus[Part[List[1], 2], Part[List[1], 3]]",
                2,
                QUIET,
            ),
            (
                "Quiet[{1}[[3]]] + {q, 3}",
                "List[Plus[q, Part[List[1], 3]], Plus[3, Part[List[1], 3]]]",
                1,
                QUIET,
            ),
            (
                "{Quiet[{1}[[i]]]+{q, 3}, i=1}",
                "List[List[Plus[1, q], 4], 1]",
                3,
                QUIET,
            ),
            (
                "f[x_]:={x,1}+{2,3}; f[Quiet[{1}[[3]]]]",
                "List[Plus[2, Part[List[1], 3]], 4]",
                1,
                QUIET,
            ),
        ] {
            run.check(source, result, (calls, 0), messages, &[]);
        }
    });
}

#[test]
fn settled_selection_definition_and_rule_results() {
    exercise(
        "children::settled_selection_definition_and_rule_results",
        |run| {
            const BAD: &str = "Part[List[1], 3]";
            const TWICE: &[&str] = &["Part::partw"; 2];
            for (source, result, calls, messages) in [
                ("f[x_]:=(g[t_]=x);f[Quiet[{1}[[3]]]]", BAD, 1, QUIET),
                ("f[x_]:=(g[t_]=x;g[4]);f[Quiet[{1}[[3]]]]", BAD, 2, PART),
                (
                    "f[x_]:=(g[t_]:=x;g[4];g[4]);f[Quiet[{1}[[3]]]]",
                    BAD,
                    3,
                    TWICE,
                ),
                ("f[x_]:=({a,b}={x,x});f[Quiet[{1}[[3]]]]", PAIR, 1, QUIET),
                (
                    "f[x_]:=({a,b}={x,x};{a,b});f[Quiet[{1}[[3]]]]",
                    PAIR,
                    3,
                    TWICE,
                ),
                ("f[x_]:=(a={3};a[[1]]=x);f[Quiet[{1}[[3]]]]", BAD, 1, QUIET),
                (
                    "f[x_]:=(a={3};a[[1]]=x;a);f[Quiet[{1}[[3]]]]",
                    "List[Part[List[1], 3]]",
                    2,
                    PART,
                ),
                (
                    "f[x_]:=ReplaceAll[x,y_Part:>{Hold[y],y,y}];f[Quiet[{1}[[3]]]]",
                    "List[Hold[Part[List[1], 3]], Part[List[1], 3], Part[List[1], 3]]",
                    1,
                    QUIET,
                ),
                (
                    "f[x_]:=ReplaceAll[x,y_Part:>{Hold[y],y,Part[{1},3],Part[{1},3]}];f[Quiet[{1}[[3]]]]",
                    "List[Hold[Part[List[1], 3]], Part[List[1], 3], Part[List[1], 3], Part[List[1], 3]]",
                    3,
                    TWICE,
                ),
                (
                    "f[x_]:=Cases[{1,x,x},y_Part:>y];f[Quiet[{1}[[3]]]]",
                    PAIR,
                    1,
                    QUIET,
                ),
                ("{a,a}/.a->Part[{1},3]", PAIR, 1, PART),
                ("{a,a}/.a:>Part[{1},3]", PAIR, 2, TWICE),
                ("{a,a}/.{a->Quiet[{1}[[3]]]}", PAIR, 1, QUIET),
                ("{a,a}/.{a:>Quiet[{1}[[3]]]}", PAIR, 2, QUIET),
                (
                    "f[x_]:=ReplaceAll[{a,a},a->x];f[Quiet[{1}[[3]]]]",
                    PAIR,
                    1,
                    QUIET,
                ),
                (
                    "f[x_]:=ReplaceAll[{a,a},a:>x];f[Quiet[{1}[[3]]]]",
                    PAIR,
                    3,
                    TWICE,
                ),
            ] {
                run.check(source, result, (calls, 0), messages, &[]);
            }
        },
    );
}
