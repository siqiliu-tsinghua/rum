use super::*;
use crate::runtime::scoping::identity::FreshClass;
use crate::runtime::test_builtins::session_with_test_control_builtins as session;
use crate::runtime::{Attribute, AttributeSet, SymbolDefinition};

#[test]
fn reservations_high_water_and_declared_stubs_survive_prefix_merge() {
    let mut source = session();
    assert_eq!(eval(&mut source, "Unique[]").to_string(), "$1");
    assert_eq!(eval(&mut source, "Unique[x]").to_string(), "x$2");
    eval(&mut source, "x$3 = 99");
    eval(&mut source, "DeclarePackage[\"Demo`\", {\"pending\"}]");
    eval(&mut source, "Demo`Private`f = 9");
    eval(&mut source, "Other`g = 10");
    source.loaded_packages = ["Other`", "Unused`", "Demo`Private`", "Demo`", "Other`"]
        .map(str::to_owned)
        .to_vec();
    source.current_context = "Ignored`".into();
    source.package_search_paths = vec!["ignored".into()];
    let bytes = encode(&source).unwrap();
    let mut stage = session();
    stage.current_context = "Target`".into();
    stage.context_path = ["System`", "Other`", "Global`", "Kept`"]
        .map(str::to_owned)
        .to_vec();
    stage.loaded_packages = vec!["Kept`".into(), "Other`".into()];
    stage.package_search_paths = vec!["retained".into()];
    stage.resource_limits.eval_memory_limit = Some(100_000_000);
    stage.begin_top_level_interrupt_budget();
    let mut s = import(&bytes, stage).unwrap();
    assert_eq!(s.current_context(), "Target`");
    assert_eq!(
        s.context_path(),
        ["Demo`", "Other`", "System`", "Global`", "Kept`"]
    );
    assert_eq!(s.loaded_packages, ["Demo`", "Kept`", "Other`"]);
    assert_eq!(
        s.package_search_paths,
        [std::path::PathBuf::from("retained")]
    );
    assert!(s.declared_stubs.contains(&Symbol::new("Demo`", "pending")));
    assert!(s.definitions[&named("$1")].is_empty());
    assert!(s.definitions[&named("x$2")].is_empty());
    assert_eq!(s.next_generated_symbol_id, 2);
    assert_eq!(
        s.checkpoint_memory_proxy_bytes(),
        Some(s.current_memory_proxy_bytes_for_test())
    );
    assert_eq!(encode(&s).unwrap(), bytes);
    // The next suffix is 3, but Global`x$3 is a real definition.
    let unique = as_symbol(&eval(&mut s, "Unique[Global`x]"));
    assert_eq!(unique, named("x$4"));
    assert_eq!(eval(&mut s, "Global`x$3"), Expr::small_integer(99));
}

#[test]
fn gc_reconstructs_the_escaped_module_root_but_never_sweeps_unique() {
    let mut source = session();
    eval(&mut source, "Module[{x}, x = 42; saved = Hold[x]; 0]");
    let local = *source.gc_candidate_gensyms.iter().next().unwrap();
    let unique = as_symbol(&eval(&mut source, "Unique[x]"));
    assert_ne!(local, unique);
    let mut stage = session();
    stage.resource_limits.eval_memory_limit = Some(100_000_000);
    stage.begin_top_level_interrupt_budget();
    let mut s = import(&encode(&source).unwrap(), stage).unwrap();
    assert_eq!(s.gc_candidate_gensyms, source.gc_candidate_gensyms);
    assert_eq!(
        s.gensym_gc_watermark,
        crate::runtime::gensym_gc_watermark(1, crate::runtime::gensym_gc_threshold())
    );
    assert_eq!(
        s.checkpoint_memory_proxy_bytes(),
        Some(s.current_memory_proxy_bytes_for_test())
    );
    s.collect_and_sweep_dead_gensyms(&[]);
    assert_eq!(
        s.definition_own_value(&local),
        Some(Expr::small_integer(42))
    );
    eval(&mut s, "ClearAll[saved]");
    s.collect_and_sweep_dead_gensyms(&[]);
    assert!(!s.definitions.contains_key(&local));
    assert!(s.definitions.contains_key(&unique));
    assert!(s.gc_candidate_gensyms.is_empty());
}

#[test]
fn attached_metadata_survives_and_standalone_metadata_is_outside_the_image() {
    let clean = encode(&session()).unwrap();
    for statement in [
        "SetAttributes[f, Listable]",
        "Options[f] = {opt -> 1}",
        "SyntaxInformation[f] = {\"ArgumentsPattern\" -> {_}}",
        "f::usage = \"note\"",
        "f::lazy := \"note\"",
    ] {
        let mut s = session();
        eval(&mut s, statement);
        assert_eq!(encode(&s).unwrap(), clean, "{statement}");
        eval(&mut s, "f[a_] := a");
        let bytes = encode(&s).unwrap();
        let restored = import(&bytes, session()).unwrap();
        assert_eq!(restored.attributes, s.attributes, "{statement}");
        assert_eq!(restored.options, s.options, "{statement}");
        assert_eq!(
            restored.syntax_information, s.syntax_information,
            "{statement}"
        );
        assert_eq!(
            restored.message_definitions, s.message_definitions,
            "{statement}"
        );
        assert_eq!(restored.message_symbol_counts, s.message_symbol_counts);
        assert_eq!(encode(&restored).unwrap(), bytes);
    }
    let mut s = session();
    let x = as_symbol(&eval(&mut s, "Unique[x, Listable]"));
    let bytes = encode(&s).unwrap();
    let restored = import(&bytes, session()).unwrap();
    assert!(restored.definitions[&x].is_empty());
    assert!(restored.attributes[&x].contains(Attribute::Listable));
    assert_eq!(encode(&restored).unwrap(), bytes);
}

#[test]
fn unsupported_units_orphan_links_mixed_tags_and_invalid_storage_fail_closed() {
    let mut s = session();
    eval(&mut s, "DefinePackage[\"Demo`\", hidden = 4]");
    assert!(!s.sealed_units.is_empty());
    assert_eq!(encode(&s), Err("sealed packages are not supported"));
    let sealed = s.sealed_units[0].private_index["hidden"];
    for id in [
        sealed.identity().unwrap(),
        1 << 61,
        (1 << 61) | (1 << 62) | 5,
        (1 << 62) | (1 << 63) | 1,
        (1 << 63) | ((1 << 61) - 1),
        17, // named generation with no namespace record
    ] {
        let mut s = session();
        let symbol = Symbol::with_identity(GLOBAL_CONTEXT, "hidden", id);
        let call = Expr::call(Expr::Atom(Atom::Symbol(symbol)), vec![]);
        s.definitions
            .insert(named("saved"), SymbolDefinition::with_own_value(call));
        assert!(encode(&s).is_err(), "accepted {id}");
    }
    let mut s = session();
    let id = FreshClass::Local.mint().unwrap();
    for text in ["a", "b"] {
        let symbol = Symbol::with_identity(GLOBAL_CONTEXT, text, id);
        s.definitions.insert(symbol, SymbolDefinition::default());
    }
    assert!(encode(&s).is_err(), "one fresh rank with two names");
    let mut s = session();
    let def = s.definitions.entry(named("x")).or_default();
    def.own_value = Some(Expr::small_integer(1));
    def.delayed_own_value = Some(Expr::small_integer(2));
    assert!(encode(&s).is_err());
}

#[test]
fn blocked_source_exposes_definitions_without_transferring_input_output_or_handlers() {
    use crate::runtime::kernel_api::ClosurePrintSink;
    use std::sync::{Arc, Mutex};

    let mut s = session();
    eval(&mut s, "$mine = 42");
    eval(&mut s, "lazy := InputString[\"later\"]");
    let expected = encode(&s).unwrap();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
        move |line| sink.lock().unwrap().push(line.to_owned()),
    )));
    let outcome = s.eval_text("Print[\"left\"]; InputString[\"pending\"]");
    assert!(outcome.is_err());
    assert!(s.pending_input_request().is_some());
    assert_eq!(encode(&s).unwrap(), expected);
    assert_eq!(lines.lock().unwrap().as_slice(), ["left"]);
    let mut restored = import(&expected, session()).unwrap();
    assert!(restored.print_sink.is_none());
    assert!(restored.pending_input_request().is_none());
    assert!(restored.pending_suspension.is_none());
    assert!(restored.queued_input_responses.is_empty());
    assert!(restored.take_prints().is_empty());
    assert!(restored.messages.is_empty());
    assert_eq!(eval(&mut restored, "$mine"), Expr::small_integer(42));
    assert!(restored.eval_text("lazy").is_err());
    assert!(restored.pending_input_request().is_some());
    assert!(s.pending_input_request().is_some());
    s.queue_input_response("unrelated");
    assert_eq!(encode(&s).unwrap(), expected);
    assert_eq!(lines.lock().unwrap().as_slice(), ["left"]);
}

#[test]
fn pending_input_is_never_a_fresh_import_destination() {
    let mut stage = session();
    assert!(stage.eval_text("InputString[\"pending\"]").is_err());
    assert!(stage.pending_input_request().is_some());
    assert!(matches!(
        import(&image("x=1"), stage),
        Err("staging session contains user state")
    ));
}

#[test]
fn restored_charges_must_fit_configured_and_active_limits() {
    let mut source = session();
    eval(&mut source, "f[x_] := heavy[x] /; valid[x]");
    let bytes = encode(&source).unwrap();
    for armed in [false, true] {
        let mut stage = session();
        stage.resource_limits.eval_memory_limit = Some(100_000_000);
        if armed {
            stage.begin_top_level_interrupt_budget();
        }
        let prior = stage.current_memory_limit;
        let restored = import(&bytes, stage).unwrap();
        assert_eq!(restored.current_memory_limit, prior);
        let bytes_held = restored.current_memory_proxy_bytes_for_test();
        let mut stage = session();
        stage.resource_limits.eval_memory_limit = Some(bytes_held - 1);
        if armed {
            stage.begin_top_level_interrupt_budget();
        }
        assert!(matches!(
            import(&bytes, stage),
            Err("restored definitions exceed memory limit")
        ));
    }
}

#[test]
fn target_protection_and_fresh_stage_are_enforced() {
    let bytes = image("x=1");
    let mut stage = session();
    let mut protected = AttributeSet::empty();
    protected.insert(Attribute::Protected);
    stage.set_attribute_set_for_symbol(named("x"), protected);
    assert!(matches!(import(&bytes, stage), Err("protected definition")));
    // A generation bump must not route around the plain protected entry.
    let mut source = session();
    eval(&mut source, "Remove[x]");
    eval(&mut source, "x=3");
    let mut stage = session();
    stage.set_attribute_set_for_symbol(named("x"), protected);
    assert!(matches!(
        import(&encode(&source).unwrap(), stage),
        Err("protected namespace override")
    ));
    let mut used = session();
    eval(&mut used, "untouched = 11");
    assert!(matches!(
        import(&bytes, used),
        Err("staging session contains user state")
    ));
}
