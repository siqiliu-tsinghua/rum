use super::*;

pub(super) fn check(mode: &str) {
    let guard = &[("guard", "True"), ("a", "4")][..];
    for (setup, subject, replies, value, kind, name, fast) in [
        (
            r#"f[x_]:=Input["a"]+x"#,
            "f[3]",
            &guard[1..],
            "7",
            "down_value",
            "f",
            true,
        ),
        (
            r#"f[x_ /; Input["guard"]] := Input["a"]+x"#,
            "f[3]",
            guard,
            "7",
            "down_value",
            "f",
            false,
        ),
        (
            "f[x_][y_] /; True := {x,y}",
            "f[1][2]",
            &[][..],
            "{1,2}",
            "sub_value",
            "f",
            false,
        ),
        (
            r#"tag /: Plus[tag,x_] := Input["a"]+x"#,
            "tag+2",
            &guard[1..],
            "6",
            "up_value",
            "tag",
            false,
        ),
        (
            r#"tag /: h[tag] := Input["a"]"#,
            "h[tag]",
            &guard[1..],
            "4",
            "up_value",
            "tag",
            false,
        ),
        (
            r#"f[OptionsPattern[]] := Input["a"]"#,
            "f[]",
            &guard[1..],
            "4",
            "down_value",
            "f",
            true,
        ),
    ] {
        let (path, snap) = pair(mode, setup, subject, replies, value);
        if mode == "disabled" {
            continue;
        }
        let symbol = Symbol::new("Global`", name);
        let source = native::parts(symbol);
        // The cache family owns the dynamic source stack. The selected
        // rule's own symbol and index are independent of that gate.
        let active_source = matches!(mode, "cache" | "all").then_some(source.clone());
        let stage = format!("call.stage.{kind}s");
        assert_eq!(phases(&path, &stage), [stage.as_str()], "{subject}");
        let matcher = format!("{kind}s.compiled_matcher");
        let matches = phases(&path, &matcher);
        if fast || kind == "up_value" {
            assert!(matches.is_empty(), "{subject}");
        } else {
            assert_eq!(matches, [matcher.as_str()]);
        }
        let selected = format!("{kind}_rhs_eval");
        let rows = path
            .iter()
            .filter_map(|(_, k)| match k {
                AggregateKey::Definition {
                    kind,
                    symbol,
                    index,
                } => Some((*kind, *symbol, *index)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(rows, [(selected.as_str(), symbol, 0)], "{subject}");
        assert_eq!(
            phases(&path, "definition.rhs."),
            ["definition.rhs.total", "definition.rhs.evaluate"]
        );
        for phase in [
            "definition.rhs.total",
            "definition.rhs.evaluate",
            "definition.rhs.finish",
        ] {
            assert_eq!(
                snap.rows[&Key::Runtime(phase.into(), active_source.clone())].vector,
                [1, 1, 0, 0, 0, 0, 0],
                "{phase} {subject}"
            );
        }
        assert_eq!(
            snap.rows[&Key::Definition(selected, source.clone(), 0)].vector,
            [1, 1, 0]
        );
        if matches!(mode, "all" | "timing") {
            let dispatch = Key::Dispatch(kind.into(), source.clone(), None);
            assert_eq!(
                snap.rows[&dispatch].vector,
                if fast {
                    [1, 0, 1, 0, 0, 0]
                } else {
                    [1, 0, 0, 0, 1, 0]
                }
            );
            if !replies.is_empty() {
                let expected = if active_source.is_some() {
                    1
                } else {
                    replies.len() as u64
                };
                let input = Key::Builtin(native::parts(Symbol::system("Input")), active_source, 1);
                assert_eq!(snap.rows[&input].vector, [expected, expected, 0]);
            }
        }
    }
    let (_, default) = pair(mode, "Default[f]=3", "Default[f]", &[], "3");
    let (_, absent) = pair(mode, "Default[f]=3", "Default[g]", &[], "Default[g]");
    if mode != "disabled" {
        let key = Key::Runtime("down_values.direct_default_lookup".into(), None);
        assert_eq!(default.rows[&key].vector, [1, 1, 0, 1, 0, 0, 0]);
        assert_eq!(absent.rows[&key].vector, [1, 1, 0, 0, 1, 0, 0]);
    }
}
