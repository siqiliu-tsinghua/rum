use super::exercise;

#[test]
fn settled_selection_computed_guard_dependencies() {
    exercise(
        "guards::settled_selection_computed_guard_dependencies",
        |run| {
            for source in [
                "f[x_]/;test[alias]:=1;alias=zz;{Quiet[Part[{1},f[x]]],test[zz]=True}",
                "f[x_]/;test[helper[x]]:=1;helper[z_]:=zz;{Quiet[Part[{1},f[x]]],test[zz]=True}",
                "f[x_]/;test[x+1]:=1;{Quiet[Part[{1},f[2]]],test[3]=True}",
                "f[x_]/;h[x]:=1;h[t]:=ok;h[z_]:=h[t];{Quiet[Part[{1},f[zz]]],ok=True}",
                "f[x_]/;Quiet[test[x]]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;If[True,test[x],False]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "{Quiet[Part[{1},If[idx,1,2]]],idx=True}",
                "{Quiet[Part[{1},Which[idx,1,True,2]]],idx=True}",
                "a:=1/;test[b];b=z;{Quiet[Part[{1},a]],test[z]=True}",
                "f[x_]/;g[x]:=1;g[y_]:=h[k[y]];k[t_]:=t;{Quiet[Part[{1},f[zz]]],h[zz]=True}",
                "f[x_]/;test[x]:=1;{Quiet[Part[{1},f[zz]]],test[zz|b]=True}",
            ] {
                run.check(source, "List[1, True]", (2, 0), &[], &[]);
            }
            for (source, expected) in [
                (
                    "f[x_]/;test[x+1]:=1;{Quiet[Part[{1},f[2]]],test[9]=True}",
                    "List[Part[List[1], f[2]], True]",
                ),
                (
                    "f[x_]/;If[False,test[x],False]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                    "List[Part[List[1], f[zz]], True]",
                ),
                (
                    "a:=1/;test[b];b=z;{Quiet[Part[{1},a]],test[zz]=True}",
                    "List[Part[List[1], a], True]",
                ),
                (
                    "f[x_]/;test[x]:=1;{Quiet[Part[{1},f[zz]]],test[_Integer]=True}",
                    "List[Part[List[1], f[zz]], True]",
                ),
                (
                    "f[x_]/;test[x]:=1;{Quiet[Part[{1},f[zz]]],test[a|b]=True}",
                    "List[Part[List[1], f[zz]], True]",
                ),
            ] {
                run.check(source, expected, (1, 0), &[], &[]);
            }
        },
    );
}

#[test]
fn settled_selection_reachable_guard_branches() {
    exercise(
        "guards::settled_selection_reachable_guard_branches",
        |run| {
            for source in [
                "ready=True;f[x_]/;If[ready,test[x],False]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "ready=False;f[x_]/;If[ready,False,test[x]]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "ready=True;f[x_]/;Which[ready,test[x],True,False]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;If[ok[x],test[x],False]:=1;ok[x_]:=True;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;If[i,test[x],False,other[x]]:=1;{Quiet[Part[{1},f[zz]]],other[zz]=True}",
                "f[x_]/;If[IntegerQ[x],test[x],False]:=1;{Quiet[Part[{1},f[2]]],test[2]=True}",
                "f[x_]/;Which[x==2,test[x],True,False]:=1;{Quiet[Part[{1},f[2]]],test[2]=True}",
                "f[x_]/;With[{y=x}, test[y]]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;Function[u,test[u]][x]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;Module[{y=x}, test[y]]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;Catch[test[x]]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
            ] {
                run.check(source, "List[1, True]", (2, 0), &[], &[]);
            }
            let prior = "List[Part[List[1], f[zz]], True]";
            for source in [
                "ready=False;f[x_]/;If[ready,test[x],False]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "ready=False;f[x_]/;Which[ready,test[x],True,False]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "ready=False;f[x_]/;ready&&test[x]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;If[x===qq,test[x],False]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;If[ok[x],test[x],False]:=1; ok[x_]:=False;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;If[IntegerQ[x],test[x],False]:=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "f[x_]/;If[TrueQ[ready],test[x],False]:=1;ready=False;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
            ] {
                run.check(source, prior, (1, 0), &[], &[]);
            }
            run.check(
                "f[x_]/;(Print[x];test[x]):=1;{Quiet[Part[{1},f[zz]]],test[zz]=True}",
                "List[1, True]",
                (2, 0),
                &[],
                &["zz", "zz"],
            );
            run.check(
                "f[x_]/;(Print[x];test[x]):=1;{Quiet[Part[{1},f[zz]]],test[yy]=True}",
                prior,
                (1, 0),
                &[],
                &["zz"],
            );
        },
    );
}

#[test]
fn settled_selection_active_guard_reads() {
    exercise("guards::settled_selection_active_guard_reads", |run| {
        // Neither the write nor a change to an unread lookup may enter
        // the other branch. Its pure function would never terminate.
        run.check(
            "f[x_]/;If[EvenQ[3],Function[u,u[u]][Function[u,u[u]]],False]:=1;Quiet[Part[{1},f[zz]]]",
            "Part[List[1], f[zz]]", (1,0), &[], &[],
        );
        for predicate in ["EvenQ[3]", "Length[{1,2}]==3", "Head[x]===Integer"] {
            run.check(
                &format!("f[x_]/;If[{predicate},(Print[7];t[x]),False]:=1;{{Quiet[Part[{{1}},f[zz]]],t[zz]=True}}"),
                "List[Part[List[1], f[zz]], True]",(1,0),&[],&[],
            );
        }
        for predicate in ["EvenQ[2]", "Length[{1,2}]==2", "Head[x]===Symbol"] {
            run.check(
                &format!("f[x_]/;If[{predicate},(Print[7];t[x]),False]:=1;{{Quiet[Part[{{1}},f[zz]]],t[zz]=True}}"),
                "List[1, True]",(2,0),&[],&["7","7"],
            );
        }
        for source in [
            "f[x_]/;ready[]:=1;ready[]:=go;go=False;{Quiet[Part[{1},f[zz]]],go=True}",
            "q[x_]/;ok:=1;f[x_]/;q[x]===1:=1;{Quiet[Part[{1},f[zz]]],ok=True}",
            "f[x_]/;test[x]:=1;{Quiet[Part[{1},f[zz]]],zz/:test[zz]=True}",
        ] {
            run.check(source, "List[1, True]", (2, 0), &[], &[]);
        }
    });
}

#[test]
fn settled_selection_declined_condition_positions() {
    exercise(
        "guards::settled_selection_declined_condition_positions",
        |run| {
            for (part, first, selector) in [
                (2, 1, "First[{f[zz]}]"),
                (3, 0, "Part[{f[zz]},1]"),
                (4, 0, "Part[{1},f[zz]]"),
                (2, 0, "Check[f[zz],2]"),
                (2, 0, "Catch[Throw[f[zz]]]"),
            ] {
                run.check(
                    &format!("f[x_]/;ok:=1;{{Quiet[Part[{{1}},{selector}]],ok=True}}"),
                    "List[1, True]",
                    (part, first),
                    &[],
                    &[],
                );
            }
            for candidate in ["f[]", "a"] {
                let rule = if candidate == "a" {
                    "a:={7}/;ok"
                } else {
                    "f[]/;ok:={7}"
                };
                run.check(
                    &format!("{rule};{{Quiet[First[{candidate}]],ok=True}}"),
                    "List[7, True]",
                    (0, 2),
                    &[],
                    &[],
                );
                run.check(
                    &format!("{rule};{{Quiet[First[{candidate}]],other=True}}"),
                    &format!("List[First[{candidate}], True]"),
                    (0, 1),
                    &[],
                    &[],
                );
            }
            run.check(
                "f[x_]/;test[x]:=1;{Quiet[{Part[{1},f[zz]],Part[{1},f[xx]]}],test[zz]=True}",
                "List[List[1, Part[List[1], f[xx]]], True]",
                (3, 0),
                &[],
                &[],
            );
            run.check(
                "f[x_]/;ok:=1; f2[x_]/;True:=1; {Quiet[Part[{1},f[zz],f2[zz]]],ok=True}",
                "List[Part[List[1], 1, 1], True]",
                (2, 0),
                &["Part::partd"],
                &[],
            );
            run.check(
                "f[x_]/;ok:=1;{Quiet[Part[{1},(f[zz];z)]],ok=True}",
                "List[Part[List[1], z], True]",
                (1, 0),
                &[],
                &[],
            );
        },
    );
}
