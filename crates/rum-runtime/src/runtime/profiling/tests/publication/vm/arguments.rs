use super::*;

fn expected(timing: bool) -> Path {
    let mut keys = Vec::new();
    let node = |depth, phase| {
        (
            depth,
            AggregateKey::Runtime {
                phase,
                source: None,
            },
        )
    };
    keys.extend([
        node(1, "evaluate.total"),
        node(2, "evaluate.once_unstable"),
        node(3, "evaluate_inner_unstable.total"),
        node(4, "evaluate_inner_unstable.call"),
        node(5, "evaluate_call.total"),
        node(6, "evaluate_call.head_eval"),
        node(6, "evaluate_call.resume_after_head"),
        node(7, "evaluate_call.dispatch"),
        node(8, "call.stage.prepare_arguments"),
        node(9, "prepare_arguments.total"),
    ]);
    for leaf in ["atom", "stable_symbol", "unstable_symbol", "call", "call"] {
        keys.push(node(10, "prepare_arguments.evaluate_arg"));
        keys.push(node(11, "evaluate_atom_fast_path.total"));
        match leaf {
            "atom" => keys.push(node(12, "evaluate_atom_fast_path.atom")),
            "stable_symbol" => keys.push(node(12, "evaluate_atom_fast_path.stable_symbol")),
            "unstable_symbol" => keys.extend([
                node(12, "evaluate_atom_fast_path.unstable_symbol"),
                node(13, "evaluate.once_unstable"),
                node(14, "evaluate_inner_unstable.total"),
                node(15, "evaluate_inner_unstable.symbol"),
            ]),
            _ => {
                keys.extend([
                    node(12, "evaluate_atom_fast_path.call"),
                    node(13, "evaluate.once_unstable"),
                    node(14, "evaluate_inner_unstable.total"),
                    node(15, "evaluate_inner_unstable.call"),
                    node(16, "evaluate_call.total"),
                    node(17, "evaluate_call.head_eval"),
                    node(17, "evaluate_call.resume_after_head"),
                    node(18, "evaluate_call.dispatch"),
                    node(19, "call.stage.prepare_arguments"),
                    node(20, "prepare_arguments.total"),
                    node(21, "prepare_arguments.evaluate_arg"),
                    node(22, "evaluate_atom_fast_path.total"),
                    node(23, "evaluate_atom_fast_path.atom"),
                    node(19, "call.stage.ordinary_builtin"),
                ]);
                if timing {
                    keys.push((
                        20,
                        AggregateKey::Builtin {
                            symbol: Symbol::system("Input"),
                            source: None,
                            arity: 1,
                        },
                    ));
                }
                keys.push(node(if timing { 21 } else { 20 }, "evaluate.total"));
            }
        }
    }
    keys
}

pub(super) fn check(mode: &str) {
    let (entered, snapshot) = pair(
        mode,
        "q=5",
        r#"h[1,z,q,Input["a"],Input["b"]]"#,
        &[("a", "6"), ("b", "7")],
        "h[1,z,5,6,7]",
    );
    let (string, _) = pair(
        mode,
        "",
        r#"InputString["str"]"#,
        &[("str", "abc")],
        r#""abc""#,
    );
    let timing = matches!(mode, "timing" | "all");
    let required = if mode == "disabled" {
        Vec::new()
    } else {
        expected(timing)
    };
    assert_eq!(entered, required, "{mode} inline argument order");
    // The same comparison must reject any missing or repeated occurrence.
    for index in 0..entered.len() {
        let mut changed = entered.clone();
        let event = changed.remove(index);
        assert_ne!(changed, required);
        changed.insert(index, event);
        if index > 0 && changed[index - 1] != event {
            changed.swap(index - 1, index);
            assert_ne!(changed, required, "reordered admission {index}");
            changed.swap(index - 1, index);
        }
        changed.insert(index, event);
        assert_ne!(changed, required);
    }
    if mode == "disabled" {
        assert_ne!(entered, expected(false));
        return;
    }
    assert_eq!(
        phases(&string, "call.stage.ordinary_builtin"),
        ["call.stage.ordinary_builtin"]
    );
    let reads = string.iter().filter(|(_, key)| {
        matches!(key, AggregateKey::Builtin { symbol, arity: 1, .. }
            if symbol.is_system_name("InputString"))
    });
    assert_eq!(reads.count(), usize::from(timing));
    let row = &snapshot.rows[&Key::Runtime("prepare_arguments.evaluate_arg".into(), None)];
    assert_eq!(row.vector, [7, 7, 0, 0, 0, 0, 0]);
    assert_eq!(row.telemetry[0], 2);
    assert_eq!(
        snapshot.rows[&Key::Runtime("evaluate.total".into(), None)].vector,
        [3, 3, 0, 0, 0, 0, 0]
    );
}
