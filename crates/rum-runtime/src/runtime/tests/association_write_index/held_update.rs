//! Exercise the evaluator entry points directly. A source-level call alone
//! goes through prepared VM work and misses the synchronous and frozen stores.
mod indexed;
mod limits;

use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::test_builtins::register_test_arithmetic_builtins;

fn session() -> Session {
    let mut s = session_with_test_control_builtins();
    register_test_arithmetic_builtins(&mut s);
    s
}

type Handler = fn(&mut Session, &[Expr]) -> Result<Expr, EvalError>;

#[test]
fn evaluator_and_vm_operators_select_the_same_value() {
    let _entry = NativeStackEntry::enter();
    let cases: &[(&str, Handler, &str, &str, &str)] = &[
        ("AddTo", Session::eval_add_to, "3", "15", "15"),
        ("SubtractFrom", Session::eval_subtract_from, "3", "9", "9"),
        ("TimesBy", Session::eval_times_by, "3", "36", "36"),
        ("DivideBy", Session::eval_divide_by, "3", "4", "4"),
        ("ApplyTo", Session::eval_apply_to, "f", "f[12]", "f[12]"),
        (
            "AppendTo",
            Session::eval_append_to,
            "3",
            "List[12, 3]",
            "List[12, 3]",
        ),
        (
            "PrependTo",
            Session::eval_prepend_to,
            "3",
            "List[3, 12]",
            "List[3, 12]",
        ),
        ("Increment", Session::eval_increment, "", "12", "13"),
        ("Decrement", Session::eval_decrement, "", "12", "11"),
        ("PreIncrement", Session::eval_pre_increment, "", "13", "13"),
        ("PreDecrement", Session::eval_pre_decrement, "", "11", "11"),
    ];
    for &(name, run, operand, result, stored) in cases {
        for vm in [false, true] {
            let mut s = session();
            let owner = install_identity_association(&mut s, "a", 42, [1, 12]);
            let other = install_association(&mut s, "a", [5]);
            if matches!(name, "AppendTo" | "PrependTo") {
                let item = Expr::small_integer(12);
                let rule = |key, value| Expr::call(system_expr("Rule"), vec![key, value]);
                let value = Expr::call(
                    system_expr("Association"),
                    vec![
                        rule(Expr::small_integer(1), Expr::small_integer(1)),
                        rule(item.clone(), Expr::call(system_expr("List"), vec![item])),
                    ],
                );
                s.definitions.entry(owner).or_default().own_value = Some(value);
            }
            let selector = Expr::small_integer(-1);
            let mut args = vec![Expr::call(
                system_expr("Part"),
                vec![Expr::Atom(Atom::Symbol(owner)), selector.clone()],
            )];
            if !operand.is_empty() {
                args.push(s.lower_text(operand).unwrap());
            }
            let actual = if vm {
                let selectors = EvaluatedPartSelectors::from_evaluated(vec![selector]);
                let operator = Symbol::new(SYSTEM_CONTEXT, name);
                match s
                    .vm_held_update(operator, &SharedArgs::new(args), Some((owner, selectors)))
                    .unwrap()
                {
                    Ok((store, update)) => {
                        let value = s.evaluate(update).unwrap();
                        store.commit(&mut s, value).unwrap()
                    }
                    Err(value) => value,
                }
            } else {
                run(&mut s, &args).unwrap()
            };
            assert_eq!(actual.to_string(), result, "{name} vm={vm}");
            assert_eq!(
                current_own_value(&s, &owner).to_string(),
                format!("Association[Rule[1, 1], Rule[12, {stored}]]"),
                "{name} vm={vm}"
            );
            assert_eq!(
                current_own_value(&s, &other).to_string(),
                "Association[Rule[5, 5]]"
            );
        }
    }
}

#[test]
fn direct_selector_and_update_resume_without_reselecting() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let owner = install_association(&mut s, "a", [1, 2]);
    let part = s.lower_text(r#"a[[(InputString["selector"];2)]]"#).unwrap();
    let update = s
        .lower_text(r#"Function[v,(InputString["update"];v+5)]"#)
        .unwrap();
    let result = s.eval_apply_to(&[part, update]);
    assert!(
        matches!(&result,Err(EvalError::InputRequired{request}) if request.prompt=="selector"),
        "{result:?}"
    );
    install_association(&mut s, "a", [3, 4]);
    let result = s.resume_suspended_evaluation("first");
    assert!(
        matches!(&result,Err(EvalError::InputRequired{request}) if request.prompt=="update"),
        "{result:?}"
    );
    install_association(&mut s, "a", [5, 6]);
    let result = s.resume_suspended_evaluation("second").unwrap();
    assert_eq!(result.to_string(), "9");
    assert_eq!(
        current_own_value(&s, &owner).to_string(),
        "Association[Rule[3, 3], Rule[4, 9]]",
        "resumed owner"
    );
}

#[test]
fn indexed_alias_and_failed_write_keep_the_old_values() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let owner = install_association(&mut s, "a", 1..=512);
    seed_direct_write_proof(&mut s, &owner);
    read_two_keys_to_build_the_index(&mut s, &owner);
    let alias = current_own_value(&s, &owner);
    let epoch = s.evaluation_epoch;
    let missing = s.lower_text("a[[System`Key[513]]]").unwrap();
    assert_eq!(
        s.eval_add_to(&[missing, Expr::small_integer(5)])
            .unwrap()
            .to_string(),
        "5"
    );
    assert_eq!(s.evaluation_epoch, epoch);
    assert!(s.association_lvalue_has_valid_direct_proof(&owner));
    let part = s.lower_text("a[[2]]").unwrap();
    assert_eq!(s.eval_increment(&[part]).unwrap().to_string(), "2");
    assert_ne!(s.evaluation_epoch, epoch);
    assert!(!s.association_lvalue_has_valid_direct_proof(&owner));
    let current = current_own_value(&s, &owner);
    let key = &[Expr::small_integer(2)];
    assert_eq!(
        s.apply_association_to_args(&alias, key),
        Some(Expr::small_integer(2))
    );
    assert_eq!(
        s.apply_association_to_args(&current, key),
        Some(Expr::small_integer(3))
    );
}

#[test]
fn qualified_key_works_even_without_a_key_builtin() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let owner = install_association(&mut s, "a", [3, 4]);
    let part = s.lower_text("a[[System`Key[4]]]").unwrap();
    let result = s.eval_add_to(&[part, Expr::small_integer(2)]).unwrap();
    assert_eq!(result.to_string(), "6");
    assert_eq!(
        current_own_value(&s, &owner).to_string(),
        "Association[Rule[3, 3], Rule[4, 6]]"
    );
}

#[test]
fn direct_postfix_resumes_a_delayed_read_before_building_the_update() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let owner = Symbol::new(GLOBAL_CONTEXT, "a");
    let delayed = s
        .lower_text(r#"System`Association[System`RuleDelayed[k, (InputString["read"];7)]]"#)
        .unwrap();
    s.definitions.entry(owner).or_default().own_value = Some(delayed);
    let part = s.lower_text(r#"a[[(InputString["choose"];1)]]"#).unwrap();
    let result = s.eval_increment(&[part]);
    assert!(
        matches!(&result,Err(EvalError::InputRequired{request}) if request.prompt=="choose"),
        "{result:?}"
    );
    let result = s.resume_suspended_evaluation("first");
    assert!(
        matches!(&result,Err(EvalError::InputRequired{request}) if request.prompt=="read"),
        "{result:?}"
    );
    let result = s.resume_suspended_evaluation("second").unwrap();
    assert_eq!(result.to_string(), "7");
    assert_eq!(
        current_own_value(&s, &owner).to_string(),
        "Association[Rule[k, 8]]"
    );
}

#[test]
fn externally_changed_owner_is_rechecked_before_and_after_suspended_work() {
    let _entry = NativeStackEntry::enter();
    for phase in ["selector", "update"] {
        for removed in [false, true] {
            let mut s = session();
            let owner = install_association(&mut s, "a", [1]);
            let target = s.lower_text(r#"a[[(InputString["selector"];1)]]"#).unwrap();
            let rhs = s
                .lower_text(r#"Function[v,(InputString["update"];v+5)]"#)
                .unwrap();
            let mut result = s.eval_apply_to(&[target, rhs.clone()]);
            assert!(
                matches!(&result,Err(EvalError::InputRequired{request}) if request.prompt=="selector")
            );
            if phase == "update" {
                result = s.resume_suspended_evaluation("first");
                assert!(
                    matches!(&result,Err(EvalError::InputRequired{request}) if request.prompt=="update")
                );
            }
            if removed {
                s.definitions.remove(&owner);
                s.removed_symbols.insert(owner);
            } else {
                let mut attributes = s.attribute_set_for_symbol(&owner);
                attributes.insert(Attribute::Protected);
                s.set_attribute_set_for_symbol(owner, attributes);
            }
            assert_eq!(
                s.resume_suspended_evaluation("last").unwrap(),
                rhs,
                "{phase} remove={removed}"
            );
            if removed {
                assert!(!s.definitions.contains_key(&owner));
            } else {
                assert_eq!(
                    current_own_value(&s, &owner).to_string(),
                    "Association[Rule[1, 1]]"
                );
            }
        }
    }
}
