use super::exercise;

const PAIR: &str = "List[Part[List[1], 3], Part[List[1], 3]]";
const BAD: &str = "Part[List[1], 3]";
const QUIET: &[&str] = &[];
const PART: &[&str] = &["Part::partw"];

#[test]
fn settled_selection_rewrite_boundaries() {
    exercise("traversal::settled_selection_rewrite_boundaries", |run| {
        for (source, answer, calls, messages) in [
            ("{Quiet[{1}[[3]]],{1}[[3]]} /. q->4", PAIR, 2, PART),
            (
                "{Quiet[{1}[[3]]],{1}[[3]]} /. x_Part :> {x,x}",
                "List[List[Part[List[1], 3], Part[List[1], 3]], List[Part[List[1], 3], Part[List[1], 3]]]",
                2,
                PART,
            ),
            (
                "{Quiet[{1}[[3]]],{1}[[3]]} /. x_Part :> {x,Part[{1},3],Hold[x]}",
                "List[List[Part[List[1], 3], Part[List[1], 3], Hold[Part[List[1], 3]]], List[Part[List[1], 3], Part[List[1], 3], Hold[Part[List[1], 3]]]]",
                4,
                &["Part::partw"; 3],
            ),
            (
                "{Quiet[{1}[[3]]],q} /. q :> {Part[{1},3],Part[{1},3]}",
                "List[Part[List[1], 3], List[Part[List[1], 3], Part[List[1], 3]]]",
                3,
                &["Part::partw"; 2],
            ),
            (
                "{Quiet[{1}[[3]]],1}/. 1 -> 0",
                "List[Part[List[0], 3], 0]",
                2,
                PART,
            ),
            ("{Quiet[{1}[[3]]],1}/. 3 -> 1", "List[1, 1]", 2, QUIET),
            (
                "{{q,Quiet[{1}[[3]]]},{{1}[[3]],q}} /. q -> Sequence[0,1,2]",
                "List[List[0, 1, 2, Part[List[1], 3]], List[Part[List[1], 3], 0, 1, 2]]",
                2,
                PART,
            ),
            (
                "{{q,Quiet[{1}[[3]]]},{{1}[[3]],q}} /. x_Part :> Sequence[x,x]",
                "List[List[q, Part[List[1], 3], Part[List[1], 3]], List[Part[List[1], 3], Part[List[1], 3], q]]",
                2,
                PART,
            ),
            (
                "{Quiet[{1}[[3]]],q} //. {q->p,p->z}",
                "List[Part[List[1], 3], z]",
                1,
                QUIET,
            ),
            (
                "Replace[{Quiet[{1}[[3]]],q}, x_Part :> {x,x}, {1}]",
                "List[List[Part[List[1], 3], Part[List[1], 3]], q]",
                1,
                QUIET,
            ),
        ] {
            run.check(source, answer, (calls, 0), messages, &[]);
        }
    });
}

#[test]
fn settled_selection_traversal_and_callbacks() {
    exercise(
        "traversal::settled_selection_traversal_and_callbacks",
        |run| {
            for (source, answer, calls, messages) in [
                (
                    "With[{y=Quiet[{1}[[3]]]},Map[Function[x,y],{1,2}]]",
                    PAIR,
                    1,
                    QUIET,
                ),
                (
                    "With[{y=Quiet[{1}[[3]]]},Map[Function[x,{y,x}],{Quiet[{1}[[3]]],2}]]",
                    "List[List[Part[List[1], 3], Part[List[1], 3]], List[Part[List[1], 3], 2]]",
                    2,
                    QUIET,
                ),
                ("Table[Quiet[{1}[[3]]],{2}]", PAIR, 2, QUIET),
                (
                    "Table[If[j==1,Quiet[{1}[[idx]]],idx=1],{j,2}]",
                    "List[1, 1]",
                    2,
                    QUIET,
                ),
                (
                    "Map[Function[x,x],{Quiet[{1}[[3]]],Quiet[{1}[[3]]]}]",
                    PAIR,
                    2,
                    QUIET,
                ),
                (
                    "Map[Identity,{Quiet[{1}[[3]]],Quiet[{1}[[3]]]}]",
                    PAIR,
                    2,
                    QUIET,
                ),
                ("Select[{Quiet[{1}[[3]]],Part[{1},3]},True&]", PAIR, 2, PART),
                (
                    "SelectFirst[{Quiet[{1}[[3]]],Part[{1},3]},True&]",
                    BAD,
                    2,
                    PART,
                ),
                (
                    "Select[{Quiet[{1}[[3]]],Part[{1},3]},False&]",
                    "List[]",
                    2,
                    PART,
                ),
                (
                    "AnyTrue[{Quiet[{1}[[3]]],Part[{1},3]},False&]",
                    "False",
                    2,
                    PART,
                ),
                (
                    "Fold[Function[{a,x},x],1,{Quiet[{1}[[3]]],Quiet[{1}[[3]]]}]",
                    BAD,
                    2,
                    QUIET,
                ),
                (
                    "Fold[Function[{a,x},a],Quiet[{1}[[3]]],{1,2}]",
                    BAD,
                    1,
                    QUIET,
                ),
                (
                    "FoldList[Function[{a,x},a],Quiet[{1}[[3]]],{1,2}]",
                    "List[Part[List[1], 3], Part[List[1], 3], Part[List[1], 3]]",
                    1,
                    QUIET,
                ),
                (
                    "FoldList[Function[{a,x},a],{Quiet[{1}[[3]]],1,2}]",
                    "List[Part[List[1], 3], Part[List[1], 3], Part[List[1], 3]]",
                    1,
                    QUIET,
                ),
                (
                    "FoldList[Function[{a,x},x],{Quiet[{1}[[3]]],1,Quiet[{1}[[3]]]}]",
                    "List[Part[List[1], 3], 1, Part[List[1], 3]]",
                    2,
                    QUIET,
                ),
                (
                    "FoldList[Function[{a,x},x],1,{Quiet[{1}[[3]]],1,Quiet[{1}[[3]]]}]",
                    "List[1, Part[List[1], 3], 1, Part[List[1], 3]]",
                    2,
                    QUIET,
                ),
                (
                    "FoldList[Function[{a,x},a],{Quiet[{1}[[3]]]}]",
                    "List[Part[List[1], 3]]",
                    1,
                    QUIET,
                ),
                ("Fold[Function[{a,x},a],{Quiet[{1}[[3]]]}]", BAD, 1, QUIET),
                (
                    "FoldList[Function[{a,x},{a,x}],{Quiet[{1}[[3]]],Quiet[{1}[[3]]]}]",
                    "List[Part[List[1], 3], List[Part[List[1], 3], Part[List[1], 3]]]",
                    2,
                    QUIET,
                ),
                (
                    "FoldList[Function[{a,x},a],Quiet[{1}[[3]]],{}]",
                    "List[Part[List[1], 3]]",
                    1,
                    QUIET,
                ),
                ("SelectFirst[{1},False&,Quiet[{1}[[3]]]]", BAD, 1, QUIET),
                (
                    "Scan[Function[x,Quiet[{1}[[x]]]],{2,3}];Part[{1},3]",
                    BAD,
                    3,
                    PART,
                ),
                ("Scan[Function[x,x],{Quiet[{1}[[3]]]}];1", "1", 1, QUIET),
            ] {
                run.check(source, answer, (calls, 0), messages, &[]);
            }
        },
    );
}

#[test]
fn settled_selection_collection_positions() {
    exercise("traversal::settled_selection_collection_positions", |run| {
        for (source, expected, calls, messages) in [
            ("Sow[Quiet[{1}[[3]]]]", BAD, 1, QUIET),
            (
                "Reap[Sow[Quiet[{1}[[3]]]]]",
                "List[Part[List[1], 3], List[List[Part[List[1], 3]]]]",
                1,
                QUIET,
            ),
            (
                "Reap[Sow[Quiet[{1}[[3]]]];Sow[Part[{1},3]];9]",
                "List[9, List[List[Part[List[1], 3], Part[List[1], 3]]]]",
                2,
                PART,
            ),
            (
                "Reap[Sow[Quiet[{1}[[3]]],a];5,{b,a,_},Function[{k,v},v]]",
                "List[5, List[List[], List[List[Part[List[1], 3]]], List[List[Part[List[1], 3]]]]]",
                1,
                QUIET,
            ),
            (
                "Reap[Sow[Quiet[{1}[[3]]],a], _, Function[{k,v},{v, Part[{1},3]}]]",
                "List[Part[List[1], 3], List[List[List[Part[List[1], 3]], Part[List[1], 3]]]]",
                2,
                PART,
            ),
            (
                "Reap[Reap[Sow[Quiet[{1}[[3]]]]]]",
                "List[List[Part[List[1], 3], List[List[Part[List[1], 3]]]], List[List[Part[List[1], 3]]]]",
                1,
                QUIET,
            ),
            (
                "Reap[Sow[1,Quiet[{1}[[3]]]],_,Function[{k,v},k]]",
                "List[1, List[Part[List[1], 3]]]",
                1,
                QUIET,
            ),
            (
                "Reap[Catch[Sow[Quiet[{1}[[3]]]];Throw[2]]]",
                "List[2, List[List[Part[List[1], 3]]]]",
                1,
                QUIET,
            ),
            (
                "Cases[{Quiet[{1}[[3]]]},_]",
                "List[Part[List[1], 3]]",
                1,
                QUIET,
            ),
            ("Cases[{{Quiet[{1}[[3]]],{1}[[3]]}},_Part,2]", PAIR, 2, PART),
            (
                "Cases[{1,Quiet[{1}[[3]]],2},x_Part:>{x,x}]",
                "List[List[Part[List[1], 3], Part[List[1], 3]]]",
                1,
                QUIET,
            ),
            (
                "Cases[{1,Quiet[{1}[[3]]],2},x_Part:>{x,Part[{1},3]}]",
                "List[List[Part[List[1], 3], Part[List[1], 3]]]",
                2,
                PART,
            ),
            (
                "Cases[{1,2},x_:>Part[{1},x+1]]",
                "List[Part[List[1], 2], Part[List[1], 3]]",
                2,
                &["Part::partw"; 2],
            ),
            (
                "Cases[{Quiet[{1}[[3]]]},x_ /; Length[x]==2]",
                "List[Part[List[1], 3]]",
                1,
                QUIET,
            ),
            ("Cases[{Quiet[{1}[[3]]]},x_?f]", "List[]", 1, QUIET),
            (
                "Cases[<|\"a\"->Quiet[{1}[[3]]]|>,_]",
                "List[Part[List[1], 3]]",
                1,
                QUIET,
            ),
        ] {
            run.check(source, expected, (calls, 0), messages, &[]);
        }
    });
}
