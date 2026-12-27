//! Check the installer plan on either side of the host's private staging boundary.
use super::*;

fn plus(s: &mut Session, n: i64) {
    s.install_system_down_value(
        TrustedSystemDownValueLhs::default_for_plus(),
        Expr::small_integer(n),
    );
}

fn times(s: &mut Session, n: i64) {
    s.install_system_down_value(
        TrustedSystemDownValueLhs::default_for_times(),
        Expr::small_integer(n),
    );
}

fn default_lhs(head: Expr) -> Expr {
    Expr::call(Expr::system_symbol("Default"), vec![head])
}

#[test]
fn replay_keeps_first_position_and_last_value_after_the_source_has_gone() {
    let plan = {
        let mut source = Session::empty();
        times(&mut source, 11);
        plus(&mut source, 12);
        times(&mut source, 13);
        plus(&mut source, 14);
        source.install_system_own_value("Constant", Expr::small_integer(15));
        source.install_system_own_value("Constant", Expr::small_integer(16));
        let plan = BuiltinRegistrations::capture(&source, false);
        times(&mut source, 90);
        source.install_system_own_value("Constant", Expr::small_integer(91));
        plan
    };
    let owner = Symbol::system("Default");
    for _ in 0..2 {
        let mut stage = Session::empty();
        plan.apply(&mut stage).unwrap();
        assert_eq!(
            stage.installed_system_down_values[&owner],
            [
                (
                    default_lhs(Expr::system_symbol("Times")),
                    Expr::small_integer(13)
                ),
                (
                    default_lhs(Expr::system_symbol("Plus")),
                    Expr::small_integer(14)
                ),
            ],
        );
        assert!(stage.is_installed_system_down_values_symbol(&owner));
        assert_eq!(
            stage.definition_own_value(&Symbol::system("Constant")),
            Some(Expr::small_integer(16)),
        );
        assert_eq!(
            stage.encode_binary_snapshot().unwrap(),
            Session::empty().encode_binary_snapshot().unwrap(),
        );
    }
}

#[test]
fn only_changed_rows_are_written_and_reconciled_marker_charges_match() {
    let seed = || {
        let mut session = Session::empty();
        plus(&mut session, 0);
        times(&mut session, 1);
        session.install_system_own_value("Kept", Expr::string("kept"));
        session.install_system_own_value("Changed", Expr::small_integer(2));
        session
    };
    let mut source = seed();
    for changes in 0..=2 {
        if changes == 1 {
            plus(&mut source, 25);
        } else if changes == 2 {
            source.install_system_own_value("Changed", Expr::string("updated"));
        }
        let mut stage = seed();
        stage.current_memory_limit = Some(usize::MAX);
        stage.note_accounting_arm();
        let epoch = stage.evaluation_epoch;
        BuiltinRegistrations::capture(&source, true)
            .apply(&mut stage)
            .unwrap();
        assert_eq!(stage.evaluation_epoch - epoch, changes);
        let owner = Symbol::system("Default");
        assert!(stage.is_installed_system_down_values_symbol(&owner));
        assert_eq!(stage.installed_system_down_values[&owner].len(), 2);
        assert_eq!(
            stage.installed_system_down_values[&owner][0].1,
            Expr::small_integer(if changes == 0 { 0 } else { 25 })
        );
        // The test build checks the independently recomputed charge for every owner.
        assert!(stage.checkpoint_memory_proxy_bytes().is_some());
    }
}

#[test]
fn inherited_attributes_invalidate_a_cached_empty_mask_on_the_stage() {
    let name = "SnapshotFallback";
    let symbol = Symbol::system(name);
    let mut source = Session::empty();
    source.register_builtin(BuiltinSpec::with_hold(
        name,
        "initial",
        HoldAttribute::HoldFirst,
        MemoryGrowthContract::NonAmplifying,
    ));
    source.register_builtin(BuiltinSpec::new(
        name,
        "overlay",
        MemoryGrowthContract::NonAmplifying,
    ));
    let mut stage = Session::empty();
    stage.current_memory_limit = Some(usize::MAX);
    stage.note_accounting_arm();
    assert!(stage.cached_attribute_set_for_symbol(&symbol).is_empty());
    let revision = stage.attribute_revision;
    BuiltinRegistrations::capture(&source, false)
        .apply(&mut stage)
        .unwrap();
    assert_eq!(stage.attribute_revision, revision + 1);
    assert_eq!(
        stage.cached_attribute_set_for_symbol(&symbol),
        AttributeSet::from_hold(HoldAttribute::HoldFirst)
    );
    assert!(stage.checkpoint_memory_proxy_bytes().is_some());
}

#[test]
fn malformed_own_markers_defer_failure_to_apply() {
    let constant = Symbol::system("Constant");
    for owner in [
        constant,
        Symbol::new(GLOBAL_CONTEXT, "Constant"),
        Symbol::with_identity(SYSTEM_CONTEXT, "Constant", 7),
    ] {
        let mut source = Session::empty();
        source.installed_system_own_values.insert(owner);
        if owner != constant {
            source
                .definitions
                .entry(owner)
                .or_default()
                .store_own_value(Expr::small_integer(1), Box::default(), false);
        }
        let plan = BuiltinRegistrations::capture(&source, false);
        assert!(plan.apply(&mut Session::empty()).is_err(), "{owner:?}");
    }
    for delayed in [false, true] {
        let mut source = Session::empty();
        source.install_system_own_value("Constant", Expr::small_integer(1));
        let guards: Box<[Expr]> = if delayed {
            Box::default()
        } else {
            Box::new([Expr::system_symbol("True")])
        };
        source
            .definitions
            .get_mut(&constant)
            .unwrap()
            .store_own_value(Expr::small_integer(2), guards, delayed);
        let plan = BuiltinRegistrations::capture(&source, false);
        assert!(
            plan.apply(&mut Session::empty()).is_err(),
            "delayed={delayed}"
        );
    }
}

#[test]
fn only_exact_trusted_default_keys_are_admitted() {
    let owner = Symbol::system("Default");
    let plus = Expr::system_symbol("Plus");
    let lhs = default_lhs(plus.clone());
    let global = Symbol::new(GLOBAL_CONTEXT, "Default");
    let fresh = Symbol::with_identity(SYSTEM_CONTEXT, "Plus", 7);
    for (key, bad) in [
        (global, lhs),
        (
            owner,
            Expr::call(Expr::Atom(Atom::Symbol(global)), vec![plus.clone()]),
        ),
        (
            owner,
            default_lhs(Expr::contextual_symbol(GLOBAL_CONTEXT, "Plus")),
        ),
        (owner, default_lhs(Expr::Atom(Atom::Symbol(fresh)))),
        (owner, default_lhs(Expr::system_symbol("Power"))),
        (
            owner,
            Expr::call(
                Expr::system_symbol("Default"),
                vec![plus.clone(), plus.clone()],
            ),
        ),
        (owner, plus),
    ] {
        let mut source = Session::empty();
        source
            .installed_system_down_values
            .insert(key, vec![(bad.clone(), Expr::small_integer(1))]);
        let plan = BuiltinRegistrations::capture(&source, false);
        assert!(
            plan.apply(&mut Session::empty()).is_err(),
            "{key:?} {bad:?}"
        );
    }
}

#[test]
fn incompatible_order_or_extra_rows_fail_before_the_wire_reader() {
    let mut source = Session::empty();
    plus(&mut source, 0);
    // An extra entry, then a complete but differently ordered prefix.
    for _ in 0..2 {
        let mut stage = Session::empty();
        times(&mut stage, 1);
        plus(&mut stage, 0);
        let plan = BuiltinRegistrations::capture(&source, false);
        assert!(plan.apply(&mut stage).is_err());
        times(&mut source, 1);
    }
}

#[test]
fn a_typed_store_that_splits_guards_cannot_pass_prefix_verification() {
    let mut source = Session::empty();
    source.install_system_down_value(
        TrustedSystemDownValueLhs::default_for_plus(),
        Expr::call(
            Expr::system_symbol("Condition"),
            vec![Expr::small_integer(3), Expr::system_symbol("True")],
        ),
    );
    let plan = BuiltinRegistrations::capture(&source, false);
    assert!(plan.apply(&mut Session::empty()).is_err());
}
