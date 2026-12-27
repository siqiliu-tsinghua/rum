//! Differential checks against the runtime's own storage and accounting.
//! Encoding validates the complete borrowed image before publishing bytes.

use super::*;
use crate::runtime::debug_tools::resources::retained_atom_extra_bytes;
use crate::runtime::test_builtins::session_with_test_control_builtins as session;

fn check_live_rows(source: &Session) -> Result<()> {
    let deadline = Deadline::start()?;
    let mut nodes = values::Nodes::default();
    let mut keys = BTreeSet::new();
    let units = units::capture(source, &mut nodes, &deadline, &mut keys)?;
    let mut order = capture::Dispatch::default();
    for row in capture::rows(source, &units)? {
        order.validate(&row)?;
    }
    Ok(())
}

#[test]
fn borrowed_capture_rejects_wrong_owner_and_precedence_like_live_dispatch() {
    let mut source = session();
    for statement in [
        "z := 2",
        "f[1] := one",
        "f[x_] := general",
        "tag /: g[tag,x_] := up",
        "sub[1][x_] := nested",
        "f[3] := three /; ok",
    ] {
        eval(&mut source, statement);
    }
    check_live_rows(&source).unwrap();
    let original = encode(&source).unwrap();
    let owner = named("f");
    let mut f = source.definitions.remove(&owner).unwrap();
    f.down_values.reverse();
    source.definitions.insert(owner, f);
    let order = "invalid definition dispatch order";
    assert_eq!(check_live_rows(&source), Err(order));
    assert_eq!(encode(&source), Err(order));
    let mut f = source.definitions.remove(&owner).unwrap();
    f.down_values.reverse();
    source.definitions.insert(named("other"), f);
    let wrong = "frozen lhs does not match definition owner or kind";
    assert_eq!(check_live_rows(&source), Err(wrong));
    assert_eq!(encode(&source), Err(wrong));
    // Capture must stop on the invalid rule before inspecting metadata,
    // even if the malformed state would also fail the post-write check.
    let attrs = std::mem::take(&mut source.attributes);
    assert_eq!(encode(&source), Err(wrong));
    source.attributes = attrs;
    let f = source.definitions.remove(&named("other")).unwrap();
    source.definitions.insert(owner, f);
    assert_eq!(encode(&source).unwrap(), original);
    source.attributes.clear();
    assert_eq!(encode(&source), Err("modified installed metadata"));
}

#[test]
fn staging_arms_the_same_owners_as_a_cold_entry() {
    for fresh in [Session::new, session] {
        let mut stage = fresh();
        stage.evaluation_stack.reserve(17);
        stage.current_memory_limit = Some(usize::MAX);
        stage.note_accounting_arm();
        let route = stage.accounting_route.as_ref().unwrap();
        let owners = route.owner_bytes;
        let stack = route.evaluation_stack_bytes;
        let bytes = stage.checkpoint_memory_proxy_bytes().unwrap();
        let shadow = stage.accounting_shadow().unwrap();
        let arms = shadow.snapshot().arms;
        // Force a real reseed. An unarmed route can contain arbitrary stale
        // totals, including an earlier failed charge and a stale stack slot.
        stage.current_memory_limit = None;
        let route = stage.accounting_route.as_mut().unwrap();
        route.total_bytes = None;
        route.owner_bytes.fill(None);
        route.evaluation_stack_bytes = None;
        Budget::arm(&mut stage, Deadline::start().unwrap()).unwrap();
        let route = stage.accounting_route.as_ref().unwrap();
        assert_eq!(shadow.snapshot().arms, arms + 1);
        assert_eq!(route.owner_bytes, owners);
        assert_eq!(route.evaluation_stack_bytes, stack);
        assert_eq!(stage.checkpoint_memory_proxy_bytes(), Some(bytes));
        assert_eq!(stage.current_memory_proxy_bytes_for_test(), bytes);
    }
}

#[test]
fn import_invalidates_warmed_caches_and_rearms_gc_like_loader_restore() {
    let mut stage = session();
    let key = named("warm");
    stage.cached_attribute_set_for_symbol(&key);
    stage.cached_expr_is_evaluation_stable(&Expr::symbol("warm"));
    assert!(!stage.attribute_set_cache.is_empty());
    let epoch = stage.evaluation_epoch;
    let revision = stage.attribute_revision;
    let symbols = stage.symbol_cache_generation;
    let calls = stage.call_stability_generation;
    let mut source = session();
    eval(&mut source, "Module[{x}, x = 42; escaped = Hold[x]; 0]");
    let bytes = encode(&source).unwrap();
    let restored = import(&bytes, stage).unwrap();
    assert_eq!(restored.attribute_revision, revision + 1);
    assert_eq!(restored.evaluation_epoch, epoch + 1);
    assert_eq!(restored.symbol_cache_generation, symbols + 1);
    assert_eq!(restored.call_stability_generation, calls + 1);
    assert!(restored.attribute_set_cache.is_empty());
    assert!(!restored.gc_candidate_gensyms.is_empty());
    let mut loader = session();
    loader.restore_gc_candidate_gensyms(restored.gc_candidate_gensyms.clone());
    assert_eq!(restored.gensym_gc_watermark, loader.gensym_gc_watermark);
}

#[test]
fn staging_atom_proxy_tracks_retained_sizes_across_signed_boundaries() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let symbol = named("α");
    let index = Index::sorted(BTreeSet::from([key(&symbol)])).unwrap();
    let check = |expr: Expr| {
        let deadline = Deadline::start().unwrap();
        let mut writer = wire::Writer::new(&deadline).unwrap();
        values::write(&expr, &index, &mut writer).unwrap();
        let bytes = writer.finish().unwrap();
        let budget = Budget::checking(deadline);
        let mut tokens = Vec::new();
        // The v1 header precedes this single test value.
        let mut input = wire::Reader::new(&bytes[16..]);
        values::Decoder::default()
            .read(&mut input, &mut tokens, &mut [false], &budget)
            .unwrap();
        let mut builder = materialize::Builder::default();
        let decoded = builder
            .value(&mut tokens.into_iter(), &[symbol], &budget)
            .unwrap();
        assert_eq!(decoded, expr);
        let Expr::Atom(atom) = &decoded else {
            panic!("expected atom")
        };
        assert_eq!(
            builder.take_charge(),
            size_of::<Expr>() + retained_atom_extra_bytes(atom)
        );
    };
    check(Expr::small_integer(0));
    check(Expr::Atom(Atom::Symbol(symbol)));
    check(Expr::string("nonempty α"));
    for shift in [7usize, 63, 71, 127, 255, 32767] {
        let edge = BigInt::from(1u8) << shift;
        for sign in [1, -1] {
            for offset in [-1, 0, 1] {
                let value: BigInt = &edge * sign + offset;
                check(Expr::integer(value.clone()));
                check(Expr::rational(Rational::new(value, 3.into()).unwrap()));
            }
        }
    }
}

#[test]
fn borrowed_patterns_match_runtime_predicates_including_malformed_calls() {
    use crate::runtime::{
        decompose_sequence_pattern, expr_contains_pattern_syntax, pattern_optional,
        pattern_orderless_sequence_items, pattern_sequence_items,
    };
    let source = session();
    let budget = Budget::checking(Deadline::start().unwrap());
    let compare = |expr: &Expr| {
        let variable = decompose_sequence_pattern(expr).is_some()
            || pattern_sequence_items(expr).is_some()
            || pattern_orderless_sequence_items(expr).is_some()
            || pattern_optional(expr).is_some();
        assert_eq!(budget.variable_arity(expr), variable, "{expr}");
        assert_eq!(
            budget.ground(expr).unwrap(),
            !expr_contains_pattern_syntax(expr),
            "{expr}"
        );
    };
    for name in [
        "Pattern",
        "Verbatim",
        "Condition",
        "PatternTest",
        "Optional",
        "Except",
        "Alternatives",
        "PatternSequence",
        "OrderlessPatternSequence",
        "Blank",
        "BlankSequence",
        "BlankNullSequence",
        "Repeated",
        "RepeatedNull",
        "OptionsPattern",
    ] {
        for args in ["", "x", "x,y", "1,2", "x,y,z"] {
            for context in ["System", "Global"] {
                compare(
                    &source
                        .lower_text(&format!("{context}`{name}[{args}]"))
                        .unwrap(),
                );
            }
        }
    }
    for spec in [
        "0",
        "3",
        "-1",
        "{}",
        "{1}",
        "{{1}}",
        "{2,1}",
        "{2,2}",
        "{0,System`Infinity}",
        "{2,3,4}",
        "{1,Global`Infinity}",
        "Global`List[1]",
    ] {
        for head in ["Repeated", "RepeatedNull"] {
            let repeated = format!("System`{head}[a,{spec}]");
            compare(&source.lower_text(&repeated).unwrap());
            compare(
                &source
                    .lower_text(&format!("System`Longest[{repeated}]"))
                    .unwrap(),
            );
        }
    }
}
