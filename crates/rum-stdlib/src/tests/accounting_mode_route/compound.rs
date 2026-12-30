//! A successful next statement alone cannot tell whether its predecessor
//! was released or simply invisible to admission.
use super::*;
use rum_core::WeakSharedArgs;
use rum_runtime::RuntimeInputRequest;
use std::cell::Cell;

const LIMIT: usize = 262_144;

thread_local! {
    static PREVIOUS: Cell<Option<WeakSharedArgs>> = const { Cell::new(None) };
}

fn fresh(_: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    // Plain list data passes the VM stability check without a cache alias.
    let args = SharedArgs::new(vec![Expr::string("x".repeat(2 * LIMIT))]);
    assert!(PREVIOUS.replace(Some(args.downgrade())).is_none());
    Ok(Expr::call_with_shared_args(system_expr("List"), args))
}

fn observe(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let previous = PREVIOUS.take().unwrap();
    assert!(
        !previous.is_alive(),
        "previous item still live at guest entry"
    );
    assert_eq!(s.active_memory_limit(), Some(LIMIT));
    Ok(Expr::small_integer(73))
}

fn installed(armed: bool) -> Session {
    let mut s = session(armed);
    // Preserve HoldAll but use extension dispatch to reach the plain handler.
    let original = *s
        .registered_builtin_specs()
        .find(|spec| spec.name == "CompoundExpression")
        .unwrap();
    s.register_builtin(BuiltinSpec {
        name: "SavedCompound",
        ..original
    });
    s.register_builtin(BuiltinSpec::ordinary(
        "Fresh",
        "Fresh list payload",
        fresh,
        MemoryGrowthContract::Delegated,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "Observe",
        "Check preceding item",
        observe,
        MemoryGrowthContract::NonAmplifying,
    ));
    s
}

fn disposal(name: &str, armed: bool, prefix: &str, wait: bool) {
    let mut s = installed(armed);
    // A wait during argument evaluation makes Fresh produce the answer on
    // wake. The next statement must fit below even the old string alone.
    let arg = if wait { r#"InputString["make"]"# } else { "" };
    let src = format!("{name}[{prefix}Fresh[{arg}],MemoryConstrained[Observe[],{LIMIT},blocked]]");
    let result = s.eval_request(&src);
    let out = if wait {
        assert_eq!(
            result.unwrap_err().error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("make")
            }
        );
        assert!(PREVIOUS.take().is_none());
        s.resume_eval_request_with_input("now").unwrap()
    } else {
        result.unwrap()
    };
    assert_eq!(out.value, Expr::small_integer(73), "{src}");
    assert!(out.messages.is_empty());
    let counters = s.accounting_shadow().unwrap().snapshot();
    let companion = armed && name == "CompoundExpression";
    assert_eq!(counters.callbacks, usize::from(companion));
    assert_eq!(counters.suspends, usize::from(companion && wait));
    assert_eq!(counters.resumes, counters.suspends);
    assert_eq!(counters.pushes, counters.pops);
}

#[test]
fn installed_companion_discards_before_next_guest() {
    disposal("CompoundExpression", true, "", false);
}

#[test]
fn installed_companion_discards_on_wake() {
    disposal("CompoundExpression", true, "", true);
}

#[test]
fn prepared_companion_discards_before_next_guest() {
    // A direct HoldAll escape forces the prepared route.
    disposal("CompoundExpression", true, "Evaluate[0],", false);
    disposal("CompoundExpression", true, "Evaluate[0],", true);
}

#[test]
fn saved_native_discards_before_next_guest() {
    for armed in [false, true] {
        disposal("SavedCompound", armed, "", false);
    }
}

#[test]
fn saved_native_discards_on_wake() {
    for armed in [false, true] {
        disposal("SavedCompound", armed, "", true);
    }
}

#[test]
fn unarmed_vm_discards_before_late_arm() {
    disposal("CompoundExpression", false, "", false);
}

#[test]
fn final_result_and_strong_alias_keep_the_observer_live() {
    for name in ["CompoundExpression", "SavedCompound"] {
        let mut s = installed(true);
        let out = s.eval_request(&format!("{name}[0,Fresh[]]")).unwrap();
        let previous = PREVIOUS.take().unwrap();
        let Expr::Call { args, .. } = &out.value else {
            panic!("expected a list result");
        };
        assert!(previous.ptr_eq(args));
        let alias = args.clone();
        drop(out);
        assert!(previous.is_alive());
        drop(alias);
        assert!(!previous.is_alive());
    }
}

#[test]
fn empty_final_and_throw_preserve_effects_across_wake() {
    for name in ["CompoundExpression", "SavedCompound"] {
        let mut s = installed(true);
        let empty = s.eval_request(&format!("{name}[]")).unwrap();
        assert_eq!(empty.value, system_expr("Null"));
        for body in [
            r#"InputString["stop"]"#,
            r#"Throw[InputString["stop"]],Print["bad"]"#,
        ] {
            let src = format!(r#"Catch[{name}[Print["before"],{body}]]"#);
            let parked = s.eval_request(&src).unwrap_err();
            assert_eq!(parked.prints, ["before"]);
            assert_eq!(
                parked.error,
                SessionRequestError::InputRequired {
                    request: RuntimeInputRequest::new("stop")
                }
            );
            let out = s.resume_eval_request_with_input("done").unwrap();
            assert_eq!(out.value, Expr::string("done"));
            assert_eq!(out.prints, ["before"]);
            assert!(out.messages.is_empty());
        }
    }
}
