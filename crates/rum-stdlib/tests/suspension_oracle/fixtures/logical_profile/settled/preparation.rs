use super::exercise;

#[test]
fn settled_selection_earlier_argument() {
    exercise("preparation::settled_selection_earlier_argument", |run| {
        // The first dispatch sees the original operands. Its changed
        // answer exposes the earlier operand under the new definitions.
        for source in [
            "Quiet[Part[{{1}},idx,(idx=1;1)]]",
            "Quiet[Part[{{1}},f[1],(f[x_]:=1;1)]]",
            "f[x_]/;flag:=1;Quiet[Part[{{1}},f[1],(flag=True;1)]]",
            "f[x_]:=x;Quiet[Part[{{1}},f[idx],(idx=1;1)]]",
            "z:=(idx=1;1);Quiet[Part[{{1}},idx,z]]",
            "v=Part;Quiet[v[{{1}},idx,(idx=1;1)]]",
            "idx=1;Quiet[Part[{1},Unevaluated[idx]]]",
        ] {
            run.check(source, "1", (2, 0), &[], &[]);
        }
        run.check(
            "Part[{{1}},idx,(idx=1;1)]",
            "1",
            (2, 0),
            &["Part::pkspec1"],
            &[],
        );
        run.check(
            "Part[{x},(x=2;3)]",
            "Part[List[2], 3]",
            (2, 0),
            &["Part::partw", "Part::partw"],
            &[],
        );
        run.check(
            "Quiet[First[x,2,Evaluate[(x={1};3)]]]",
            "First[List[1], 2, 3]",
            (0, 2),
            &[],
            &[],
        );
        run.check(
            "Quiet[First[x,2,(x={1};3)]]",
            "First[x, 2, CompoundExpression[Set[x, List[1]], 3]]",
            (0, 1),
            &[],
            &[],
        );
        for assignment in ["other=1", "f[x_]:=1", "idx=1;Clear[idx]"] {
            run.check(
                &format!("Quiet[Part[{{{{1}}}},idx,({assignment};1)]]"),
                "Part[List[List[1]], idx, 1]",
                (1, 0),
                &[],
                &[],
            );
        }
        run.check(
            "g=0;f[a_]/;(g=g+1;False):=1;{Quiet[Part[{{1}},f[1],(other=1;1)]],g}",
            "List[Part[List[List[1]], f[1], 1], 1]",
            (1, 0),
            &[],
            &[],
        );
        // A guard can change an input of its own earlier decision.
        // Its declined candidate then differs from the next lookup.
        for source in [
            "g=False;f[a_]/;If[g,True,(g=True;False)]:=1;Quiet[Part[{{1}},f[1],(other=1;1)]]",
            "g=False;f[a_]/;Which[g,True,True,(g=True;False)]:=1;Quiet[Part[{1},f[1]]]",
            "g=False;f[a_]/;(g||(g=True;False)):=1;Quiet[Part[{1},f[1]]]",
            "g=False;f[a_]/;SameQ[g,(g=True;True)]:=1;Quiet[Part[{1},f[1]]]",
        ] {
            run.check(source, "1", (2, 0), &[], &[]);
        }
        run.check(
            "g=False;f[]/;If[g,True,(g=True;False)]:={1};Quiet[First[f[]]]",
            "1",
            (0, 2),
            &[],
            &[],
        );
        // The last operand restores the old flag. The second lookup
        // declines and sets it again, so only the third can succeed.
        run.check(
            "g=False;f[a_]/;If[g,True,(g=True;False)]:=1;Quiet[Part[{{1}},f[1],(g=False;1)]]",
            "1",
            (3, 0),
            &[],
            &[],
        );
        run.check(
            "g=0;f[a_]/;(g=g+1;g=g+1;False):=1;{Quiet[Part[{{1}},f[1],(other=1;1)]],g}",
            "List[Part[List[List[1]], f[1], 1], 2]",
            (1, 0),
            &[],
            &[],
        );
        for source in [
            "g=True;f[a_]/;Block[{g=False},If[g,True,False]]:=1;{Quiet[Part[{1},f[1]]],other=1}",
            "g=True;f[a_]/;Module[{z=False},If[z,True,False]]:=1;{Quiet[Part[{1},f[1]]],other=1}",
        ] {
            run.check(source, "List[Part[List[1], f[1]], 1]", (1, 0), &[], &[]);
        }
        run.check(
            "f[x_]/;(h[x];ok):=1;{Quiet[Part[{1},f[zz]]],h[zz]:=(ok=True)}",
            "List[1, Null]",
            (2, 0),
            &[],
            &[],
        );
        run.check(
            "f[x_]/;(h[x];ok):=1;{Quiet[Part[{1},f[zz]]],h[yy]:=(ok=True)}",
            "List[Part[List[1], f[zz]], Null]",
            (1, 0),
            &[],
            &[],
        );
    });
}

#[test]
fn settled_selection_preparation_lookups() {
    exercise(
        "preparation::settled_selection_preparation_lookups",
        |run| {
            for source in [
                "Quiet[Part[{{1}},idx,(idx:=1;1)]]",
                "Quiet[Part[{{1}},f[1],(f[x_]/;True:=1;1)]]",
                "Quiet[Part[{{1}},i[zz],(zz/:i[zz]=1;1)]]",
                "Quiet[Part[{{1}},f[1][2],(f[x_][y_]:=1;1)]]",
            ] {
                run.check(source, "1", (2, 0), &[], &[]);
            }
            for rule in ["f[x_,x_]:=1", "f[___,a]:=1"] {
                run.check(
                    &format!("{rule};Quiet[Part[{{{{1}}}},f[1,2],(other=1;1)]]"),
                    "Part[List[List[1]], f[1, 2], 1]",
                    (1, 0),
                    &[],
                    &[],
                );
            }
            run.check(
                "x=x;Quiet[Part[{{1}},x,(other=1;1)]]",
                "Part[List[List[1]], x, 1]",
                (1, 0),
                &[],
                &[],
            );
            run.check(
                "Quiet[Part[{Hold[idx]},(idx=1;2)]]",
                "Part[List[Hold[idx]], 2]",
                (1, 0),
                &[],
                &[],
            );
            run.check(
                "Quiet[Part[{{1}},Unevaluated[(Print[42];1)],1]]",
                "1",
                (2, 0),
                &[],
                &["42"],
            );
            run.check(
                "Quiet[Part[{{1}},idx,(Remove[idx];1)]]",
                r#"Part[List[List[1]], Removed["idx"], 1]"#,
                (2, 0),
                &[],
                &[],
            );
            run.check(
                "g=0;f[a_]/;(g=g+1;flag):=1;{Quiet[Part[{{1}},f[1],(flag=True;1)]],g}",
                "List[1, 2]",
                (2, 0),
                &[],
                &[],
            );
            run.check(
                "y=1;f[a_]/;y==2:=1;Quiet[Part[{{1}},idx,f[1],(idx=1;1)]]",
                "Part[List[List[1]], 1, f[1], 1]",
                (2, 0),
                &[],
                &[],
            );
            for source in [
                "Quiet[Part[{{1}},Part[{1},idx],(idx=1;1)]]",
                "f[x_]/;flag:=1; Quiet[Part[{{1}},Part[{1},f[zz]],(flag=True;1)]]",
            ] {
                run.check(source, "1", (4, 0), &[], &[]);
            }
        },
    );
}
