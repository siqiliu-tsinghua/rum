use super::*;
use crate::runtime::{
    AttributeSet, MessageDefinition, MessageNameKey, SymbolDefinition, options::SymbolOptions,
};

const REGISTER: &str = r#"DefinePackage["P`", Public[{f}], PackageScope[{g}],
    SetAttributes[tag, ReadProtected]; SetAttributes[f, Listable]]"#;

fn source() -> Session {
    let mut s = session();
    assert_eq!(eval(&mut s, REGISTER), Expr::string("P`"));
    s
}

fn atom(s: Symbol) -> Expr {
    Expr::Atom(Atom::Symbol(s))
}

fn table<const N: usize>(entries: [(Symbol, Expr, bool); N]) -> SymbolOptions {
    SymbolOptions::from_snapshot(
        entries.into_iter().map(Ok),
        &Budget::checking(Deadline::start().unwrap()),
    )
    .unwrap()
}

fn key_for(symbol: Symbol) -> MessageNameKey {
    MessageNameKey {
        symbol,
        tag: "link".into(),
    }
}

fn linked(s: &mut Session, owner: Symbol, tag: Symbol, other: Symbol) {
    let tree = Expr::call(atom(tag), vec![atom(other), atom(tag)]);
    s.options.insert(
        owner,
        table([(tag, tree.clone(), true), (other, atom(tag), false)]),
    );
    s.syntax_information.insert(owner, tree.clone());
    s.message_definitions.insert(
        key_for(owner),
        MessageDefinition {
            immediate: Some(atom(tag)),
            delayed: Some(tree),
        },
    );
}

fn verify(s: &Session, owner: Symbol, tag: Symbol, other: Symbol) {
    let tree = Expr::call(atom(tag), vec![atom(other), atom(tag)]);
    let options = &s.options[&owner];
    assert_eq!(options.len(), 2);
    assert_eq!(options.iter().next(), Some((&tag, &tree, true)));
    assert_eq!(options.iter().last(), Some((&other, &atom(tag), false)));
    assert_eq!(s.syntax_information[&owner], tree);
    let definition = &s.message_definitions[&key_for(owner)];
    assert_eq!(definition.immediate, Some(atom(tag)));
    assert_eq!(definition.delayed.as_ref(), Some(&tree));
    assert_eq!(s.message_symbol_counts[&owner], 1);
}

#[test]
fn undefined_exports_attach_current_state_and_same_spelling_decoys_remain_plain() {
    let mut s = source();
    let tag = private(&s, "P`", "tag");
    let decoy = Symbol::new(tag.context(), tag.name());
    let f = Symbol::new("P`", "f");
    let g = Symbol::new("P`PackageScope`", "g");
    assert!(s.attributes[&f].contains(Attribute::Listable));
    let with_static = import(&encode(&s).unwrap(), session()).unwrap();
    assert!(with_static.attributes[&f].contains(Attribute::Listable));
    eval(&mut s, "ClearAttributes[P`f, Listable]");
    eval(&mut s, "SetAttributes[P`PackageScope`g, Protected]");
    for owner in [f, g] {
        assert!(!s.definitions.contains_key(&owner));
        linked(&mut s, owner, tag, decoy);
    }
    s.loaded_packages = vec!["P`".into(), "Unrelated`".into()];
    let bytes = encode(&s).unwrap();
    // All four private stores may be changed or cleared independently.
    s.attributes
        .insert(tag, AttributeSet::from_attribute(Attribute::Temporary));
    linked(&mut s, tag, tag, decoy);
    assert_eq!(encode(&s).unwrap(), bytes);
    let mut stage = session();
    stage.resource_limits.eval_memory_limit = Some(usize::MAX);
    stage.begin_top_level_interrupt_budget();
    let copy = import(&bytes, stage).unwrap();
    let new = private(&copy, "P`", "tag");
    assert_ne!(tag, new);
    assert_ne!(decoy, new);
    assert_eq!(copy.loaded_packages, ["P`"]);
    assert_eq!(copy.context_path()[0], "P`");
    assert!(!copy.attributes.contains_key(&f));
    assert!(copy.attributes[&g].contains(Attribute::Protected));
    assert_eq!(
        copy.attributes[&new],
        AttributeSet::from_attribute(Attribute::ReadProtected)
    );
    assert!(!copy.options.contains_key(&new));
    assert!(!copy.syntax_information.contains_key(&new));
    assert!(!copy.message_definitions.contains_key(&key_for(new)));
    for owner in [f, g] {
        verify(&copy, owner, new, decoy);
        assert!(!copy.definitions.contains_key(&owner));
    }
    assert_eq!(
        copy.checkpoint_memory_proxy_bytes(),
        Some(copy.current_memory_proxy_bytes_for_test())
    );
    assert_eq!(encode(&copy).unwrap(), bytes);
    let mut target = session();
    target.set_attribute_set_for_symbol(g, AttributeSet::from_attribute(Attribute::Protected));
    assert_eq!(
        import(&bytes, target).err(),
        Some("protected metadata override")
    );
}

#[test]
fn ordinary_holders_keep_multiple_units_but_each_export_is_confined_to_its_own_seals() {
    let mut s = source();
    eval(&mut s, STATE);
    let tag = private(&s, "P`", "tag");
    let foreign = private(&s, "StatePkg`", "state");
    let holder = named("holder");
    s.definitions.insert(
        holder,
        SymbolDefinition::with_own_value(Expr::small_integer(4)),
    );
    linked(&mut s, holder, tag, foreign);
    let bytes = encode(&s).unwrap();
    let copy = import(&bytes, session()).unwrap();
    verify(
        &copy,
        holder,
        private(&copy, "P`", "tag"),
        private(&copy, "StatePkg`", "state"),
    );
    assert_eq!(encode(&copy).unwrap(), bytes);
    for owner in [Symbol::new("P`", "f"), Symbol::new("P`PackageScope`", "g")] {
        each_link(&mut s, owner, foreign, "cross-unit sealed reference");
        assert_eq!(encode(&s).unwrap(), bytes);
    }
}

fn each_link(s: &mut Session, owner: Symbol, wrong: Symbol, error: &str) {
    let value = Expr::call(atom(wrong), vec![atom(named("ok"))]);
    for entry in [
        (wrong, Expr::small_integer(3), false),
        (named("opt"), value.clone(), true),
    ] {
        s.options.insert(owner, table([entry]));
        assert_eq!(encode(s).err(), Some(error));
        s.options.remove(&owner);
    }
    s.syntax_information.insert(owner, value.clone());
    assert_eq!(encode(s).err(), Some(error));
    s.syntax_information.remove(&owner);
    for delayed in [true, false] {
        let mut template = MessageDefinition::default();
        if delayed {
            template.delayed = Some(value.clone());
        } else {
            template.immediate = Some(value.clone());
        }
        s.message_definitions.insert(key_for(owner), template);
        assert_eq!(encode(s).err(), Some(error));
        s.message_definitions.remove(&key_for(owner));
    }
}

#[test]
fn retired_owners_and_every_retired_metadata_link_fail_on_save() {
    let mut s = source();
    let stale = private(&s, "P`", "tag");
    eval(&mut s, REGISTER);
    assert_ne!(private(&s, "P`", "tag"), stale);
    let clean = encode(&s).unwrap();
    each_link(&mut s, stale, named("current"), "orphaned sealed owner");
    each_link(
        &mut s,
        Symbol::new("P`", "f"),
        stale,
        "orphaned sealed symbol",
    );
    assert_eq!(encode(&s).unwrap(), clean);
    s.definitions.insert(
        named("ordinary"),
        SymbolDefinition::with_own_value(Expr::small_integer(5)),
    );
    each_link(&mut s, named("ordinary"), stale, "orphaned sealed symbol");
    let mut plain = session();
    eval(&mut plain, "ordinary = 5");
    let clean = encode(&plain).unwrap();
    each_link(
        &mut plain,
        named("ordinary"),
        stale,
        "unsupported sealed identity",
    );
    assert_eq!(encode(&plain).unwrap(), clean);
}
