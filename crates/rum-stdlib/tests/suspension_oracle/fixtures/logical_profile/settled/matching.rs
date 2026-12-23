use super::exercise;

const BAD: &str = "Part[List[1], 3]";

#[test]
fn settled_selection_match_attempts() {
    exercise("matching::settled_selection_match_attempts", |run| {
        for source in [
            "f[x_]/; test[x]:=x;test[a_]:=True;f[Quiet[{1}[[3]]]]",
            "f[x_]/; TrueQ[Head[x]===Part]:=x;f[Quiet[{1}[[3]]]]",
            "f[x_?test]:=x;test[a_]:=True;f[Quiet[{1}[[3]]]]",
            "f[___,y_]:=y; f[1,Quiet[{1}[[3]]]]",
            "f[x:(_Part|_First)]:=x;f[Quiet[{1}[[3]]]]",
            "f[(x_Part|x_First)]:=x;f[Quiet[{1}[[3]]]]",
            "SetAttributes[f,Orderless];f[z,x_]:=x;f[z,Quiet[{1}[[3]]]]",
            "SetAttributes[f,Orderless];f[x_,z]:=x;f[z,Quiet[{1}[[3]]]]",
            "SetAttributes[f,Orderless];f[z,x_]:=x;f[Quiet[{1}[[3]]],z]",
            "SetAttributes[f,Orderless];f[x_,z]:=x;f[Quiet[{1}[[3]]],z]",
            "Quiet[Part[{1},3]]/. x_Part /; IntegerQ[Length[x]]:>x",
        ] {
            run.check(source, BAD, (1, 0), &[], &[]);
        }
        run.check(
            "f[x_?test]:=x;test[a_]:=False;f[Quiet[{1}[[3]]]]",
            "f[Part[List[1], 3]]",
            (1, 0),
            &[],
            &[],
        );
        run.check(
            "f[(x_Part|x_First)]:=x;f[Quiet[First[{}]]]",
            "First[List[]]",
            (0, 1),
            &[],
            &[],
        );
        run.check(
            "f[x_:1,y_]:={y,x};f[Quiet[{1}[[3]]]]",
            "List[Part[List[1], 3], 1]",
            (1, 0),
            &[],
            &[],
        );
        run.check(
            "SetAttributes[f,Orderless];f[x_,z]:={x,Part[{1},2]};f[z,Quiet[{1}[[3]]]]",
            "List[Part[List[1], 3], Part[List[1], 2]]",
            (2, 0),
            &["Part::partw"],
            &[],
        );
        run.check(
            "f[___,y_]:={y,y};f[1,2,Quiet[{1}[[3]]]]",
            "List[Part[List[1], 3], Part[List[1], 3]]",
            (1, 0),
            &[],
            &[],
        );
    });
}

#[test]
fn settled_selection_call_heads_and_spliced_arguments() {
    exercise(
        "matching::settled_selection_call_heads_and_spliced_arguments",
        |run| {
            let once: &[&str] = &["Part::partw"];
            for (source, expected, calls, messages) in [
                (
                    "f[x_][y_]:=x;f[Quiet[{1}[[3]]]][2]",
                    "Part[List[1], 3]",
                    (1, 0),
                    &[] as &[&str],
                ),
                (
                    "f[x_][y_]:=y;f[2][Quiet[{1}[[3]]]]",
                    "Part[List[1], 3]",
                    (1, 0),
                    &[],
                ),
                (
                    "f[x_][y_]:={x,y,x};f[Quiet[{1}[[3]]]][Quiet[{1}[[2]]]]",
                    "List[Part[List[1], 3], Part[List[1], 2], Part[List[1], 3]]",
                    (2, 0),
                    &[],
                ),
                (
                    "f[x_][y_]:={Hold[x],y,x};f[Quiet[{1}[[3]]]][Part[{1},3]]",
                    "List[Hold[Part[List[1], 3]], Part[List[1], 3], Part[List[1], 3]]",
                    (2, 0),
                    once,
                ),
                (
                    "f[a_,y_]:=y; f[Sequence[1,Quiet[{1}[[3]]]]]",
                    "Part[List[1], 3]",
                    (1, 0),
                    &[],
                ),
                (
                    "f[x__, y_]:={x,y}; f[Sequence[1,Quiet[{1}[[3]]]],2]",
                    "List[1, Part[List[1], 3], 2]",
                    (1, 0),
                    &[],
                ),
                (
                    "f[x__, y_]:={y,x}; f[1,Sequence[Quiet[{1}[[3]]],2]]",
                    "List[2, 1, Part[List[1], 3]]",
                    (1, 0),
                    &[],
                ),
                (
                    "SetAttributes[f,Orderless];f[x__,z]:={x}; f[a,z,Quiet[{1}[[3]]]]",
                    "List[a, Part[List[1], 3]]",
                    (1, 0),
                    &[],
                ),
                (
                    "SetAttributes[f,Orderless];f[x_,y_]:={x,y};f[Quiet[{1}[[3]]],Part[{1},3]]",
                    "List[Part[List[1], 3], Part[List[1], 3]]",
                    (2, 0),
                    once,
                ),
                (
                    "SetAttributes[f,Orderless];f[x_,y_]:={x,y};f[Part[{1},3],Quiet[{1}[[3]]]]",
                    "List[Part[List[1], 3], Part[List[1], 3]]",
                    (2, 0),
                    once,
                ),
                (
                    "SetAttributes[f,Orderless];f[x_,y_]:={x,y};f[Quiet[{1}[[3]]],Quiet[First[{}]]]",
                    "List[First[List[]], Part[List[1], 3]]",
                    (1, 1),
                    &[],
                ),
                (
                    "SetAttributes[f,Orderless];f[x_?g,y_]:={x,y};g[t_]:=True;f[Quiet[{1}[[3]]],2]",
                    "List[Part[List[1], 3], 2]",
                    (1, 0),
                    &[],
                ),
                (
                    "{1,Quiet[{1}[[3]]]} /. {___,x_}:>{x,x}",
                    "List[Part[List[1], 3], Part[List[1], 3]]",
                    (1, 0),
                    &[],
                ),
            ] {
                run.check(source, expected, calls, messages, &[]);
            }
        },
    );
}
