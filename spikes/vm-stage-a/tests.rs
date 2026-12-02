use std::collections::{HashSet, VecDeque};
use std::mem::{discriminant, size_of};

use rum_core::{BigInt, Expr, Symbol};

use super::bytecode::{Instruction, Traversal};
use super::frames::{Code, Each, Event, Frame};
use super::host::{compare, compile, program};
use super::machine::Outcome;

fn int(value: i64) -> Expr {
    Expr::small_integer(value)
}

fn text(value: &str) -> Expr {
    Expr::string(value)
}

fn list(items: Vec<Expr>) -> Expr {
    Expr::call(Expr::system_symbol("List"), items)
}

#[test]
fn blank_definition_adds_one() {
    compare("f[x_] := x + 1; f[2]", &[], int(3));
}

#[test]
fn delayed_definition_pauses_once_and_resumes_to_the_reply() {
    compare(
        r#"f[x_] := InputString["p"]; f[2]"#,
        &[("p", "  2+3  ")],
        text("  2+3  "),
    );
    compare(
        "f[x_] := (InputString[x]; x); 40 + f[2]",
        &[("2", "")],
        int(42),
    );
}

#[test]
fn map_named_function_adds_one() {
    compare(
        "Map[Function[x, x + 1], {1, 2, 3}]",
        &[],
        list(vec![int(2), int(3), int(4)]),
    );
}

#[test]
fn map_and_scan_pause_inside_callback_in_element_order() {
    let plan = [("3", "third"), ("1", ""), ("2", "second")];
    for (name, mode) in [("Map", Traversal::Map), ("Scan", Traversal::Scan)] {
        let source = format!("{name}[Function[x, {{x, InputString[x], x + 1}}], {{3,1,2}}]");
        let mut mapped = Vec::new();
        let mut trace = Vec::new();
        for (n, (prompt, answer)) in [3, 1, 2].into_iter().zip(plan) {
            mapped.push(list(vec![int(n), text(answer), int(n + 1)]));
            trace.extend([Event::Callback(mode, int(n)), Event::Read(prompt.into())]);
        }
        let expected = if mode == Traversal::Map {
            list(mapped)
        } else {
            Expr::system_symbol("Null")
        };
        assert_eq!(compare(&source, &plan, expected).trace, trace);
    }
}

#[test]
fn direct_and_paused_nested_calls_agree_on_value_and_call_trace() {
    let source = r#"readItem[z_] := {z, InputString[z], InputString["again"], z+1};
        visit[x_] := Map[Function[y, readItem[y]], x]; {99, visit[{2,1}]}"#;
    let plan = [
        ("2", "first"),
        ("again", "A"),
        ("1", "last"),
        ("again", "B"),
    ];
    let first = list(vec![int(2), text("first"), text("A"), int(3)]);
    let second = list(vec![int(1), text("last"), text("B"), int(2)]);
    let expected = list(vec![int(99), list(vec![first.clone(), second])]);
    let actual = compare(source, &plan, expected);
    let mut trace = vec![Event::Call(
        Symbol::from_name("visit"),
        list(vec![int(2), int(1)]),
    )];
    for n in [2, 1] {
        trace.extend([
            Event::Callback(Traversal::Map, int(n)),
            Event::Call(Symbol::from_name("readItem"), int(n)),
            Event::Read(n.to_string()),
            Event::Read("again".into()),
        ]);
    }
    assert_eq!(actual.trace, trace);

    // Inspect a live continuation in the second element. The root's first list
    // operand, the completed Map prefix and the callee's first operand coexist.
    let mut step = compile(source).unwrap().run(&mut VecDeque::new()).unwrap();
    for (_, line) in &plan[..2] {
        let Outcome::Suspended(pause) = step else {
            panic!("expected first element to pause")
        };
        step = pause.resume(line).unwrap();
    }
    let Outcome::Suspended(pause) = step else {
        panic!("expected second element to pause")
    };
    assert!(matches!(
        pause.frames(),
        [
            Frame::Code(_),
            Frame::Code(_),
            Frame::Each(_),
            Frame::Code(_),
            Frame::Code(_)
        ]
    ));
    assert_eq!(pause.operands(), [int(99), first, int(1)]);

    let code = program(source).unwrap();
    let ops = code.blocks.iter().flatten();
    let kinds = ops.clone().map(discriminant).collect::<HashSet<_>>().len();
    assert_eq!(kinds, 9);
    println!(
        "nested program: {} blocks, {} instructions, {kinds} kinds; paused with {} frames",
        code.blocks.len(),
        ops.count(),
        pause.frames().len()
    );
    println!(
        "inline bytes: Instruction={} Frame={} Code={} Each={} Expr={}",
        size_of::<Instruction>(),
        size_of::<Frame>(),
        size_of::<Code>(),
        size_of::<Each>(),
        size_of::<Expr>()
    );
}

#[test]
fn exact_symbol_is_literal_and_blank_binds_only_its_own_call() {
    let source = "f[x] := 7; f[y_] := y; f[x] := 9; g[x_] := {x, f[x], free[x]}; {g[z], f[x]}";
    let row = list(vec![
        Expr::symbol("z"),
        Expr::symbol("z"),
        Expr::call(Expr::symbol("free"), vec![Expr::symbol("z")]),
    ]);
    compare(source, &[], list(vec![row, int(9)]));
    compare(
        "same[2] := x; outer[x_] := same[x]; outer[2]",
        &[],
        Expr::symbol("x"),
    );
}

#[test]
fn nested_iterators_capture_and_shadow_lexical_parameters_across_reads() {
    let source = "Map[Function[x, {Map[Function[y, {x + y, InputString[x]}], {1}],
        Map[Function[x, x + 1], {10}]}], {2,3}]";
    let row = |sum, line| {
        list(vec![
            list(vec![list(vec![int(sum), text(line)])]),
            list(vec![int(11)]),
        ])
    };
    compare(
        source,
        &[("2", "a"), ("3", "b")],
        list(vec![row(3, "a"), row(4, "b")]),
    );
}

#[test]
fn slot_callback_suspends_inside_scan_nested_in_map() {
    compare(
        "Map[Function[x, Scan[Function[InputString[x + #]], {1,2}]], {3,5}]",
        &[("4", "a"), ("5", "b"), ("6", "c"), ("7", "d")],
        list(vec![
            Expr::system_symbol("Null"),
            Expr::system_symbol("Null"),
        ]),
    );
}

#[test]
fn empty_traversals_skip_callback_and_integer_plus_is_exact() {
    compare("Map[Function[x, InputString[]], {}]", &[], list(vec![]));
    compare(
        "Scan[Function[x, InputString[]], {}]",
        &[],
        Expr::system_symbol("Null"),
    );
    compare(
        "9223372036854775807 + 1",
        &[],
        Expr::integer(BigInt::from(i64::MAX) + 1),
    );
    compare("InputString[]", &[("", "")], text(""));
}

#[test]
fn deep_guest_calls_park_and_return_using_vm_frames() {
    let program =
        |n| format!(r#"f[0] := InputString["bottom"]; f[n_] := (f[Plus[n,-1]]; n); f[{n}]"#);
    compare(&program(3), &[("bottom", "ok")], int(3));
    let deep = program(2048);
    let mut queued = VecDeque::from(["ok"]);
    let Outcome::Done(direct) = compile(&deep).unwrap().run(&mut queued).unwrap() else {
        panic!("prequeued base case requested input");
    };
    assert!(queued.is_empty());
    let step = compile(&deep).unwrap().run(&mut VecDeque::new()).unwrap();
    let Outcome::Suspended(pause) = step else {
        panic!("expected a read at the base case")
    };
    assert_eq!(pause.frames().len(), 2050);
    assert_eq!(pause.request.prompt, "bottom");
    let Outcome::Done(done) = pause.resume("ok").unwrap() else {
        panic!("replayed the base case")
    };
    assert_eq!(done.value, int(2048));
    assert_eq!(done.trace.len(), 2050);
    assert_eq!(done, direct);
}

#[test]
fn unsupported_patterns_heads_and_operands_are_rejected() {
    for source in [
        "f[",
        "f[x_Integer] := x",
        "f[x__, y_] := x",
        "Map[g,{1}]",
        "Table[x,{x,2}]",
    ] {
        assert!(compile(source).is_err(), "{source}");
    }
    for source in ["Plus[1,x]", "Scan[Function[x,x], 1]"] {
        assert!(
            compile(source).unwrap().run(&mut VecDeque::new()).is_err(),
            "{source}"
        );
    }
}
