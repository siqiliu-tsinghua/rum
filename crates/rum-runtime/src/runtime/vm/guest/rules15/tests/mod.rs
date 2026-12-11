use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::machine::probe::with_turn_observer;
use crate::runtime::{Capability, CapabilityPolicy, SessionRequestError, test_builtins};

mod accounting;
mod domain;
mod stops;

fn session() -> Session {
    let mut s = Session::new_suspension_vm();
    test_builtins::register_test_control_builtins(&mut s);
    test_builtins::register_test_vm_template_builtins(&mut s);
    test_builtins::register_test_arithmetic_builtins(&mut s);
    s.install_vm_iterator_preflight(|_, _, _, _| Ok(()));
    s.bind_core_vm_builtins();
    s
}

fn g() -> Symbol {
    Symbol::new("Global`", "g")
}

fn fixture(width: usize) -> (Session, Expr) {
    let mut s = session();
    let pairs = (1..=width)
        .map(|i| format!("k{i}->{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let value = s.eval_request(&format!("g={{{pairs}}}")).unwrap().value;
    (s, value)
}

#[test]
fn selected_rule_list_returns_without_building_its_own_value_block() {
    let _entry = NativeStackEntry::enter();
    for width in [1, 3, 16, 17] {
        for ordinary in [true, false] {
            let (mut s, value) = fixture(width);
            let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
            let mut m = Machine::new(&s, Expr::Atom(Atom::Symbol(g()))).unwrap();
            m.program.observed_body = Some((value.clone(), 0, 0));
            let mark = m.program.watermark();
            assert_eq!(m.run_until_input(&mut s).unwrap(), value);
            let (_, builds, issues) = m.program.observed_body.as_ref().unwrap();
            let compiled = usize::from(ordinary || width == 17);
            assert_eq!(
                (*builds, *issues),
                (compiled, compiled),
                "selected width {width}, ordinary={ordinary}"
            );
            assert_eq!(m.program.watermark(), mark);
        }
    }
}

#[test]
fn live_binding_and_pair_checks_decline_before_warming_any_key() {
    let _entry = NativeStackEntry::enter();
    for setting in [
        "wide",
        "delayed",
        "guard",
        "downvalue",
        "string",
        "system-key",
        "first",
        "last",
        "dynamic",
        "block-key",
        "list-attrs",
        "rule-attrs",
        "replaced-rule",
        "list-handler",
        "denied",
    ] {
        let (mut s, original) = fixture(if setting == "wide" { 17 } else { 3 });
        match setting {
            "delayed" => {
                s.eval_request("g:={k1->1,k2->2,k3->3}").unwrap();
            }
            "guard" => {
                s.definitions.get_mut(&g()).unwrap().store_own_value(
                    original,
                    vec![system_expr("True")].into(),
                    false,
                );
            }
            "downvalue" => {
                s = session();
                s.eval_request("g[x_] := x").unwrap();
                s.store_immediate_symbol_own_value(g(), original);
            }
            "string" => {
                s.eval_request("g={k1->1,k2->\"two\"}").unwrap();
            }
            "system-key" => {
                s.eval_request("g={k1->1,Null->2}").unwrap();
            }
            "first" => {
                s.eval_request("k1=17").unwrap();
            }
            "last" => {
                s.eval_request("k3=23").unwrap();
            }
            "dynamic" => {
                s.push_dynamic_own_value_binding(g(), None);
            }
            "block-key" => {
                s.push_dynamic_own_value_binding(
                    Symbol::new("Global`", "k3"),
                    Some(Expr::small_integer(23)),
                );
            }
            "list-attrs" | "rule-attrs" => {
                let sym = Symbol::system(if setting == "list-attrs" {
                    "List"
                } else {
                    "Rule"
                });
                s.set_attribute_set_for_symbol(
                    sym,
                    s.attribute_set_for_symbol(&sym).with(Attribute::HoldAll),
                );
            }
            "replaced-rule" | "list-handler" | "denied" => {
                let mut spec = s
                    .builtin_dispatch_spec_for_symbol(&Symbol::system("Rule"))
                    .unwrap();
                if setting == "list-handler" {
                    spec.name = "List";
                }
                if setting == "denied" {
                    spec.capability = Capability::FileRead;
                }
                s.register_builtin(spec);
                if setting == "denied" {
                    s.bind_core_vm_builtins();
                    s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
                }
            }
            "wide" => (),
            _ => unreachable!(),
        }
        let val = own_value(&s, g()).unwrap().unwrap();
        let mut m = Machine::new(&s, Expr::small_integer(0)).unwrap();
        s.clear_evaluation_caches();
        let before = s.stable_symbol_cache.len();
        assert!(
            !m.read_rules15(&mut s, g(), &val).unwrap(),
            "admitted {setting}"
        );
        assert_eq!(
            before,
            s.stable_symbol_cache.len(),
            "declined key write: {setting}"
        );
        assert!(m.active_evaluations.is_empty());
    }
}

#[test]
fn rebound_keys_delayed_return_and_input_use_ordinary_evaluation() {
    let (mut s, _) = fixture(3);
    let value = s.eval_request("Block[{k1=17},g]").unwrap().value;
    assert_eq!(value, s.lower_text("{17->1,k2->2,k3->3}").unwrap());
    s.eval_request("g:=Return[19]").unwrap();
    assert_eq!(s.eval_request("g").unwrap().value, Expr::small_integer(19));
    s.eval_request("g:=(g;8)").unwrap();
    assert!(s.eval_request("g").unwrap().termination.is_some());
    s.eval_request(r#"g:=(InputString["rhs"];27)"#).unwrap();
    assert!(
        matches!(s.eval_request("g").unwrap_err().error,SessionRequestError::InputRequired{request} if request.prompt=="rhs")
    );
    assert_eq!(
        s.resume_eval_request_with_input("ok").unwrap().value,
        Expr::small_integer(27)
    );
}

#[test]
fn rebinding_during_input_finishes_the_captured_rule_sequence() {
    let (mut s, _) = fixture(3);
    s.eval_request(r#"k1:=(InputString["key"];11)"#).unwrap();
    let parked = s.eval_request("g").unwrap_err();
    assert!(
        matches!(parked.error,SessionRequestError::InputRequired{request} if request.prompt=="key")
    );
    let replacement = s.lower_text("{newkey->99}").unwrap();
    s.store_immediate_symbol_own_value(g(), replacement.clone());
    s.store_immediate_symbol_own_value(Symbol::new("Global`", "k3"), Expr::small_integer(22));
    let returned = s.resume_eval_request_with_input("reply").unwrap();
    assert_eq!(returned.value, s.lower_text("{11->1,k2->2,22->3}").unwrap());
    assert_eq!(s.eval_request("g").unwrap().value, replacement);
}
