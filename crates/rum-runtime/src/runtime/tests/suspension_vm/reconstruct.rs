use super::*;

fn session() -> Session {
    let mut s = vm_session();
    test_builtins::register_test_control_builtins(&mut s);
    test_builtins::register_test_arithmetic_builtins(&mut s);
    for name in [
        "MatchQ",
        "Replace",
        "ReplaceList",
        "ReplaceAll",
        "ReplaceAllUnheld",
        "ReplaceRepeated",
        "ReplaceAt",
    ] {
        s.register_vm_fixture(BuiltinSpec::ordinary(
            name,
            "",
            |s, h, _| s.vm_forbidden_native(h, "entered native rewrite builtin"),
            MemoryGrowthContract::Incremental,
        ));
    }
    s
}

fn run(s: &mut Session, source: &str) -> Expr {
    let expr = s.lower_text(source).unwrap();
    let mut m = Machine::new(s, expr).unwrap();
    m.run_until_input(s).unwrap()
}

#[test]
fn a_wide_miss_drops_the_staged_rebuild_suffix() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let value = run(&mut s, "Replace[{1,2,3,4,5,6,7,8}, z -> 0, {1}]");
    assert_eq!(value, s.lower_text("{1,2,3,4,5,6,7,8}").unwrap());
    assert_eq!(
        s.rewrite_rebuilds_elided, 1,
        "the unchanged root rebuild is elided"
    );
}

#[test]
fn a_changed_child_forces_the_rebuild() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let value = run(&mut s, "Replace[{1,2,3}, 2 -> 20, {1}]");
    assert_eq!(value, s.lower_text("{1,20,3}").unwrap());
    assert_eq!(s.rewrite_rebuilds_elided, 0);
}

#[test]
fn heads_and_negative_levels_keep_their_own_children() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let value = run(
        &mut s,
        "Replace[f[1], f -> 9, {0, Infinity}, Heads -> False]",
    );
    assert_eq!(value, s.lower_text("f[1]").unwrap());
    assert_eq!(s.rewrite_rebuilds_elided, 1);

    let value = run(&mut s, "Replace[{1,{2,3}}, 2 -> 20, {-1}]");
    assert_eq!(value, s.lower_text("{1,{20,3}}").unwrap());
    assert_eq!(s.rewrite_rebuilds_elided, 1);
}

#[test]
fn a_splicing_rhs_still_rebuilds_every_sibling() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let value = run(&mut s, "Replace[{1,2}, 1 -> Sequence[7,8], {1}]");
    assert_eq!(value, s.lower_text("{7,8,2}").unwrap());
    assert_eq!(s.rewrite_rebuilds_elided, 0);
}

#[test]
fn exact_leaves_compare_in_place_without_losing_a_mismatch() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    for (source, expected) in [
        ("MatchQ[{1,2},{1,2}]", "True"),
        ("MatchQ[{1,2},{1,3}]", "False"),
        ("MatchQ[{1,2},{1,2,3}]", "False"),
        ("MatchQ[{1,2,3},{1,2}]", "False"),
    ] {
        assert_eq!(run(&mut s, source), system_expr(expected), "{source}");
    }
}

#[test]
fn boolean_deliveries_keep_the_canonical_system_symbols() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    for (source, expected) in [
        ("MatchQ[{1,2},{1,2}]", "True"),
        ("MatchQ[{1,2},{1,3}]", "False"),
        ("MemberQ[{1,2,3}, 2]", "True"),
        ("MemberQ[{1,2,3}, 9]", "False"),
        ("FreeQ[{1,2,3}, 9]", "True"),
        ("FreeQ[{1,2,3}, 2]", "False"),
    ] {
        let value = run(&mut s, source);
        assert_eq!(value, system_expr(expected), "{source}");
    }
    assert_eq!(
        run(&mut s, "Count[{1,2,3}, _Integer]"),
        s.lower_text("3").unwrap()
    );
}

#[test]
fn a_wide_expansion_reserves_the_work_it_pushes() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let items: Vec<String> = (0..400).map(|i| i.to_string()).collect();
    let list = items.join(",");
    let source = format!("Replace[{{{list}}}, z -> 0, {{1}}]");
    let expected = s.lower_text(&format!("{{{list}}}")).unwrap();
    crate::runtime::vm::reconstruct::probe::reset();
    let value = run(&mut s, &source);
    assert_eq!(value, expected);
    assert_eq!(
        crate::runtime::vm::reconstruct::probe::unreserved_growths(),
        0,
        "each expansion must reserve the work it pushes"
    );
}

#[test]
fn a_suspending_guard_after_an_exact_prefix_prompts_once() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let expr = s
        .lower_text(r#"MatchQ[{1,2}, {1, x_ /; InputString["g?"] === "yes"}]"#)
        .unwrap();
    let mut m = Machine::new(&s, expr).unwrap();
    let mut prompts = Vec::new();
    let mut matched = None;
    for _ in 0..1000 {
        match m.run_until_input(&mut s) {
            Ok(value) => {
                matched = Some(value);
                break;
            }
            Err(EvalError::InputRequired { request }) => {
                prompts.push(request.prompt);
                m.values.push(s.resume_suspended_evaluation("yes").unwrap());
            }
            Err(err) => panic!("unexpected {err:?}"),
        }
    }
    assert_eq!(matched, Some(system_expr("True")));
    assert_eq!(prompts, ["g?"], "the exact prefix does not re-prompt");
}

#[test]
fn a_wide_collection_keeps_its_walk_in_the_work_slot() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let items: Vec<String> = (1..=64).map(|i| i.to_string()).collect();
    let list = items.join(",");
    let source = format!("Count[{{{list}}}, x_String, {{1}}]");
    crate::runtime::vm::reconstruct::probe::reset_transitions();
    let value = run(&mut s, &source);
    assert_eq!(value, s.lower_text("0").unwrap());
    assert_eq!(
        crate::runtime::vm::reconstruct::probe::in_place_leaves(),
        64,
        "each element's named Blank leaf compares where it sits"
    );
    assert_eq!(
        crate::runtime::vm::reconstruct::probe::in_place_booleans(),
        64,
        "each verdict is delivered where it sits"
    );
    assert_eq!(
        crate::runtime::vm::reconstruct::probe::resident_collect_steps(),
        130,
        "64 matched scan turns, 64 verdict turns and 2 non-matching nodes stay in the slot"
    );
}

#[test]
fn a_wide_atom_blank_collection_answers_inline() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let items: Vec<String> = (1..=64).map(|i| i.to_string()).collect();
    let list = items.join(",");
    let miss = format!("Count[{{{list}}}, _String, {{1}}]");
    crate::runtime::vm::reconstruct::probe::reset_transitions();
    assert_eq!(run(&mut s, &miss), s.lower_text("0").unwrap());
    assert_eq!(
        crate::runtime::vm::reconstruct::probe::in_place_leaves(),
        0,
        "atom Blank misses need no match leaf turn"
    );
    assert_eq!(
        crate::runtime::vm::reconstruct::probe::in_place_booleans(),
        0,
        "atom Blank misses need no verdict turn"
    );
    assert_eq!(
        crate::runtime::vm::reconstruct::probe::resident_collect_steps(),
        66,
        "64 atom scans, one non-matching root and one finish stay in the slot"
    );
    let hit = format!("Count[{{{list}}}, _Integer, {{1}}]");
    crate::runtime::vm::reconstruct::probe::reset_transitions();
    assert_eq!(run(&mut s, &hit), s.lower_text("64").unwrap());
    assert_eq!(
        crate::runtime::vm::reconstruct::probe::resident_collect_steps(),
        66,
        "atom Blank hits also answer during the scan turn"
    );
}

#[test]
fn resident_collections_keep_their_values() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    for (source, expected) in [
        ("Count[{1,2,3}, _Integer]", "3"),
        ("Count[{1,2,3}, _String]", "0"),
        ("MemberQ[{1,2,3}, 2]", "True"),
        ("MemberQ[{1,2,3}, 9]", "False"),
        ("FreeQ[{1,2,3}, 9]", "True"),
        ("FreeQ[{1,2,3}, 2]", "False"),
    ] {
        assert_eq!(
            run(&mut s, source),
            s.lower_text(expected).unwrap(),
            "{source}"
        );
    }
}

mod exact;
