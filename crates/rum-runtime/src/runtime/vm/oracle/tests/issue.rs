//! Negative grants and the issue sites that don't go through a callback opcode.
use super::*;
use crate::runtime::vm::{feedback, reconstruct::library};

#[test]
fn listening_to_a_replaced_head_grants_no_route() {
    let mut s = session();
    let name = Symbol::system("Map");
    s.register_builtin(map_spec());
    s.test_vm_bind_oracle_witness("Map", None);
    CALLS.set([0; 3]);
    s.with_vm_events(name, Hooks { inspect: tally, issue: None }, |s| {
        assert!(!s.vm_is_witness(name));
        let err = s.eval_request("Map[Function[x,x],(effect=1;{0})]").unwrap_err();
        assert!(matches!(err.error,SessionRequestError::Other{message} if message.contains("unsupported handler or attributes for Map")));
        assert_eq!(CALLS.get(), [0; 3]);
        assert_eq!(s.eval_request("effect").unwrap().value, Expr::symbol("effect"));
    });
}

#[test]
fn changed_prepared_attributes_are_refused_at_issue_not_compile() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let mut s = session();
    let rule = Symbol::system("Rule");
    s.set_attribute_set_for_symbol(
        rule,
        s.attribute_set_for_symbol(&rule)
            .with(crate::runtime::Attribute::HoldAll),
    );
    let call = s.lower_text("Rule[1,effect=1]").unwrap();
    let machine = crate::runtime::vm::machine::Machine::new(&s, call).unwrap();
    assert!(
        matches!(machine.drive(&mut s), Err(EvalError::VmError(message))
        if message == "unsupported handler or attributes for Rule")
    );
    assert_eq!(
        s.eval_request("effect").unwrap().value,
        Expr::symbol("effect")
    );
}

#[test]
fn same_driver_reinstall_during_advance_cannot_issue_its_old_child() {
    fn reinstall(
        s: &mut Session,
        _: Symbol,
        _: &SharedArgs,
        _: &mut feedback::Cursor,
        _: Option<Expr>,
    ) -> Result<feedback::Step, EvalError> {
        s.install_vm_feedback_driver(reinstall);
        Ok(feedback::Step::Evaluate(s.lower_text("stale=1").unwrap()))
    }
    let mut s = session();
    s.register_vm_fixture(BuiltinSpec::ordinary(
        "Select",
        "",
        |s, h, _| s.vm_forbidden_native(h, "entered native Select"),
        MemoryGrowthContract::Delegated,
    ));
    s.install_vm_feedback_driver(reinstall);
    let err = s.eval_request("Select[{0},f]").unwrap_err();
    assert!(
        matches!(err.error,SessionRequestError::Other{message} if message.contains("stale VM binding for Select"))
    );
    assert_eq!(
        s.eval_request("stale").unwrap().value,
        Expr::symbol("stale")
    );
}

#[test]
fn prepared_fold_observes_application_after_arguments_and_both_body_entries() {
    let mut s = session();
    s.register_vm_fixture(BuiltinSpec::ordinary(
        "Fold",
        "",
        |s, h, _| s.vm_forbidden_native(h, "entered native Fold"),
        MemoryGrowthContract::Delegated,
    ));
    s.install_vm_feedback_driver(|_, _, _, _, _| panic!("did not select the prepared Fold"));
    CALLS.set([0; 3]);
    s.with_vm_events(Symbol::system("Fold"),Hooks{inspect:tally,issue:None},|s| {
        // A symbolic seed requires real guest argument preparation; once the
        // first callback returns a string, the second uses the compiled body.
        let first=s.eval_request("Fold[Function[{a,x},InputString[x]],seed,{1,2}]").unwrap_err();
        assert!(matches!(first.error,SessionRequestError::InputRequired{request} if request.prompt=="1"));
        assert_eq!(CALLS.get(),[2,1,1]);
        let second=s.resume_eval_request_with_input("one").unwrap_err();
        assert!(matches!(second.error,SessionRequestError::InputRequired{request} if request.prompt=="2"));
        assert_eq!(s.resume_eval_request_with_input("two").unwrap().value,Expr::string("two"));
        assert_eq!(CALLS.get(),[2,2,2]);
    });
}

fn issued(_: &Session, _: Symbol, event: Event<'_>) {
    let mut n = CALLS.get();
    match event {
        Event::DriverCallback => n[0] += 1,
        Event::ChildIssue(expr) => {
            assert!(
                matches!(expr,Expr::Call{head,..} if crate::runtime::is_system_symbol_name(head,"InputString"))
            );
            n[1] += 1;
        }
        Event::NativeHandler => n[2] += 1,
        _ => (),
    }
    CALLS.set(n);
}
const HOOKS: Hooks = Hooks {
    inspect: issued,
    issue: None,
};

#[test]
fn reconstruction_reports_only_a_resolved_driver_and_real_child() {
    let mut s = session();
    s.register_vm_fixture(BuiltinSpec::ordinary(
        "GroupBy",
        "",
        |s, h, _| s.vm_forbidden_native(h, "entered native GroupBy"),
        MemoryGrowthContract::Delegated,
    ));
    CALLS.set([0; 3]);
    s.with_vm_events(Symbol::system("GroupBy"),HOOKS,|s| {
        let source="GroupBy[{},f]";
        let err=s.eval_request(source).unwrap_err();
        assert!(matches!(err.error,SessionRequestError::Other{message} if message.contains("missing stdlib reconstruction driver")));
        assert_eq!(CALLS.get(),[0;3]);
        s.install_vm_cursor_driver(|s,_,_| Ok(library::Next::Tail(s.lower_text("InputString[]")?)));
        let wait=s.eval_request(source).unwrap_err();
        assert!(matches!(wait.error,SessionRequestError::InputRequired{..}));
        assert_eq!(CALLS.get(),[1,1,0]);
        assert_eq!(s.resume_eval_request_with_input("once").unwrap().value,Expr::string("once"));
        assert_eq!(CALLS.get(),[1,1,0]);
    });
}

#[test]
fn prepared_child_then_native_handler_cross_two_real_boundaries() {
    let mut s = session();
    s.register_vm_test_callback(BuiltinSpec::ordinary(
        "TestActual",
        "",
        |_, _, args| Ok(args[0].clone()),
        MemoryGrowthContract::NonAmplifying,
    ));
    let run = |s: &mut Session| {
        let wait = s
            .eval_request("TestActual[heldReply=InputString[]]")
            .unwrap_err();
        assert!(matches!(
            wait.error,
            SessionRequestError::InputRequired { .. }
        ));
        assert_eq!(CALLS.get(), [0, 1, 0]);
        assert_eq!(
            s.resume_eval_request_with_input("one").unwrap().value,
            Expr::string("one")
        );
        assert_eq!(CALLS.get(), [0, 1, 1]);
        assert_eq!(
            s.eval_request("heldReply").unwrap().value,
            Expr::string("one")
        );
    };
    CALLS.set([0; 3]);
    s.with_vm_events(Symbol::system("Set"), HOOKS, |s| {
        s.with_vm_events(Symbol::system("TestActual"), HOOKS, run)
    });
}
