use super::*;
use crate::runtime::{
    BuiltinSpec, CapabilityPolicy, EvalTerminationReason, HoldAttribute, MemoryGrowthContract,
    SessionRequestError, debug_tools::resources::MemoryOwner, vm::resources::ParkedMachine,
};

fn check(s: &mut Session, source: &str, expected: &str) {
    let result = s.eval_request(source).unwrap();
    assert!(
        result.messages.is_empty(),
        "{source}: {:?}",
        result.messages
    );
    assert_eq!(result.value, s.lower_text(expected).unwrap(), "{source}");
}

#[test]
fn metadata_absence_and_qualified_symbols_are_distinct() {
    let mut s = Session::new_suspension_vm();
    for head in ["Span", "Optional"] {
        let name = Symbol::system(head);
        assert!(s.builtin_dispatch_spec_for_symbol(&name).is_none());
        check(
            &mut s,
            &format!("{head}[v=2,Sequence[3,4]]"),
            &format!("{head}[2,3,4]"),
        );
        assert!(s.builtin_dispatch_spec_for_symbol(&name).is_none());
    }
    assert!(
        s.builtin_dispatch_spec_for_symbol(&Symbol::system("HoldForm"))
            .unwrap()
            .handler
            .is_none()
    );
    // Warm the canonical attribute cache before observing a different id.
    check(&mut s, "HoldForm[v]", "HoldForm[v]");
    assert!(
        crate::runtime::default_system_attribute_set(&Symbol::system("HoldForm"))
            .contains(Attribute::HoldAll)
    );
    for (context, name) in [
        ("Other`", "HoldForm"),
        ("System`", "HoldForm"),
        ("System`", "Span"),
        ("System`", "Part"),
        ("System`", "Extract"),
    ] {
        let head = Expr::Atom(Atom::Symbol(Symbol::with_identity(context, name, 71)));
        let call = Expr::call(head.clone(), vec![Expr::symbol("v")]);
        assert_eq!(
            s.evaluate(call).unwrap(),
            Expr::call(head, vec![Expr::small_integer(2)])
        );
    }
    s.register_builtin(BuiltinSpec::with_hold(
        "DataBox",
        "",
        HoldAttribute::HoldFirst,
        MemoryGrowthContract::NonAmplifying,
    ));
    check(&mut s, "DataBox[v, v]", "DataBox[v,2]");
    check(&mut s, "DataBox[Evaluate[v], v]", "DataBox[2,2]");
    check(&mut s, "Other`DataBox[v, v]", "Other`DataBox[2,2]");
    let head = Expr::Atom(Atom::Symbol(Symbol::with_identity(
        "System`", "DataBox", 71,
    )));
    assert_eq!(
        s.evaluate(Expr::call(head.clone(), vec![Expr::symbol("v")]))
            .unwrap(),
        Expr::call(head, vec![Expr::small_integer(2)])
    );
}

#[test]
fn an_installer_can_supply_unindexed_metadata_but_not_a_leaf_grant() {
    let mut s = Session::new_suspension_vm();
    let name = Symbol::system("BoxMetadata");
    assert!(crate::runtime::vm::routes::descriptor(&name).is_none());
    s.bind_core_vm_builtins(|s| {
        s.register_builtin(BuiltinSpec::with_hold(
            "BoxMetadata",
            "",
            HoldAttribute::HoldFirst,
            MemoryGrowthContract::NonAmplifying,
        ));
        s.register_builtin(BuiltinSpec::ordinary(
            "UnreviewedLeaf",
            "",
            |_, _, _| Ok(Expr::small_integer(9)),
            MemoryGrowthContract::NonAmplifying,
        ));
    });
    assert!(s.vm_metadata_head(name));
    assert!(s.engine.extension_epoch(name).is_none());
    check(
        &mut s,
        "BoxMetadata[InputString[],1+1]",
        "BoxMetadata[InputString[],2]",
    );
    let err = s.eval_request("UnreviewedLeaf[wrote=3]").unwrap_err();
    assert!(
        matches!(err.error, SessionRequestError::Other{message} if message.contains("unsupported call UnreviewedLeaf"))
    );
    check(&mut s, "wrote", "wrote");
}

#[test]
fn generated_wrappers_have_no_escape_or_splice_authority() {
    let mut s = Session::new_suspension_vm();
    check(&mut s, "v=5", "5");
    for name in ["Evaluate", "Sequence", "Unevaluated"] {
        let head = Expr::Atom(Atom::Symbol(Symbol::with_identity("System`", name, 71)));
        let raw = Expr::call(head.clone(), vec![Expr::symbol("v")]);
        let prepared = Expr::call(head, vec![Expr::small_integer(5)]);
        for owner in ["HoldForm", "HoldAll", "Span", "List"] {
            let input = Expr::call(system_expr(owner), vec![raw.clone()]);
            let expected = if owner.starts_with("Hold") {
                input.clone()
            } else {
                Expr::call(system_expr(owner), vec![prepared.clone()])
            };
            assert_eq!(s.evaluate(input).unwrap(), expected, "{owner}[{name}[v]]");
        }
    }
}

#[test]
fn a_build_distinguishes_held_raw_spliced_and_consumed_arguments() {
    let mut s = Session::new_suspension_vm();
    check(&mut s, "v=5", "5");
    for (source, expected) in [
        ("HoldForm[v,Evaluate[v],Sequence[v,v]]", "HoldForm[v,5,v,v]"),
        ("HoldRest[v,v,Evaluate[v]]", "HoldRest[5,v,5]"),
        ("HoldFirst[Sequence[v,v],v]", "HoldFirst[v,5,5]"),
        ("HoldAll[Unevaluated[v]]", "HoldAll[v]"),
        ("HoldForm[Unevaluated[v]]", "HoldForm[Unevaluated[v]]"),
        (
            "HoldAllComplete[Evaluate[v],Sequence[v,v]]",
            "HoldAllComplete[Evaluate[v],Sequence[v,v]]",
        ),
        (
            "Span[Sequence[1,2],Unevaluated[v]]",
            "Span[1,2,Unevaluated[v]]",
        ),
        ("Span[Unevaluated[Sequence[v,v]]]", "Span[5,5]"),
        ("{Unevaluated[Nothing],Unevaluated[v]}", "{Unevaluated[v]}"),
        ("Pattern[v,Blank[v]]", "Pattern[5,Blank[5]]"),
        (
            "HoldPattern[Pattern[v,Blank[v]]]",
            "HoldPattern[Pattern[v,Blank[v]]]",
        ),
    ] {
        check(&mut s, source, expected);
    }
    check(&mut s, "SetAttributes[Span,SequenceHold]", "Null");
    check(&mut s, "Span[Sequence[v,v]]", "Span[Sequence[5,5]]");
}

#[test]
fn live_head_and_attribute_changes_precede_the_first_operand() {
    let mut s = Session::new_suspension_vm();
    check(
        &mut s,
        "{SetAttributes[Span,HoldFirst],Span[x=1,y=2],x,y}",
        "{Null,Span[Set[x,1],2],x,2}",
    );
    check(
        &mut s,
        "{alias=HoldForm,alias[7],alias[x=1],x}",
        "{HoldForm,HoldForm[7],HoldForm[Set[x,1]],x}",
    );
    s.eval_request("Unprotect[HoldForm]").unwrap();
    check(
        &mut s,
        "{HoldForm=HoldRest,HoldForm[x=3,y=4],x,y}",
        "{HoldRest,HoldRest[3,Set[y,4]],3,2}",
    );
    check(&mut s, "SetAttributes[Optional,{Orderless,Flat}]", "Null");
    check(&mut s, "Optional[4,Optional[3,1]]", "Optional[1,3,4]");
    s.eval_request("Unprotect[DiffObject]").unwrap();
    check(&mut s, "SetAttributes[DiffObject,Listable]", "Null");
    check(
        &mut s,
        "DiffObject[{1,2},3]",
        "{DiffObject[1,3],DiffObject[2,3]}",
    );
}

#[test]
fn a_released_data_hold_revisits_but_new_suppression_revokes_inflight_operands() {
    let mut s = Session::new_suspension_vm();
    check(&mut s, "SetAttributes[Span,HoldAll]", "Null");
    check(
        &mut s,
        "Span[Evaluate[ClearAttributes[Span,HoldAll]],x=1]",
        "Span[Null,1]",
    );
    check(&mut s, "x", "1");
    for name in ["List", "Span"] {
        let mut s = Session::new_suspension_vm();
        let wait = s
            .eval_request(&format!("{name}[InputString[],wrote=1]"))
            .unwrap_err();
        assert!(matches!(
            wait.error,
            SessionRequestError::InputRequired { .. }
        ));
        s.set_attribute_set_for_symbol(
            Symbol::system(name),
            AttributeSet::from_hold(HoldAttribute::HoldAll),
        );
        let failure = s.resume_eval_request_with_input("ignored").unwrap_err();
        assert!(
            matches!(failure.error,SessionRequestError::Other{message} if message.contains("stale VM argument preparation"))
        );
        check(&mut s, "wrote", "wrote");
    }
}

#[test]
fn a_replanned_list_waits_on_the_child_not_the_superseded_completion() {
    let mut s = Session::new_suspension_vm();
    let wait = s
        .eval_request("Span[SetAttributes[List,HoldFirst], {wrote=1,InputString[]}]")
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    let result = s.resume_eval_request_with_input("reply").unwrap();
    assert_eq!(
        result.value,
        s.lower_text(r#"Span[Null,{wrote=1,"reply"}]"#).unwrap()
    );
    check(&mut s, "wrote", "wrote");
}

#[test]
fn held_literals_consult_live_definitions_and_attributes_before_a_builtin() {
    for name in ["HoldAll", "HoldAllComplete", "Evaluate"] {
        let mut s = Session::new_suspension_vm();
        s.eval_request(&format!("Unprotect[{name}]")).unwrap();
        check(&mut s, &format!("{name}[x_] := HoldForm[x]"), "Null");
        check(
            &mut s,
            &format!("{name}[InputString[]]"),
            "HoldForm[InputString[]]",
        );
    }
    let mut s = Session::new_suspension_vm();
    s.eval_request("Unprotect[HoldAll]").unwrap();
    check(&mut s, "ClearAttributes[HoldAll,HoldAll]", "Null");
    check(&mut s, "HoldAll[t=6]", "HoldAll[6]");
    check(&mut s, "t", "6");
}

#[test]
fn a_held_result_rechecks_the_actual_binding_and_its_arguments() {
    let mut s = Session::new_suspension_vm();
    s.register_builtin(BuiltinSpec::ordinary_with_hold(
        "HoldAll",
        "",
        HoldAttribute::HoldAll,
        |_, _, _| Ok(Expr::small_integer(11)),
        MemoryGrowthContract::NonAmplifying,
    ));
    check(&mut s, "HoldAll[1]", "11");
    check(&mut s, "Extract[{1,2},{1},HoldAll]", "11");
    check(&mut s, "Extract[{1,2},{{1},{2}},HoldAll]", "{11,11}");
    let mut s = Session::new_suspension_vm();
    check(&mut s, "TagSetDelayed[t,HoldAll[t],7]", "Null");
    check(&mut s, "Part[Hold[HoldAll[t]],1]", "7");
    s.eval_request("Unprotect[HoldAllComplete]").unwrap();
    check(&mut s, "HoldAllComplete[x_] := 8", "Null");
    check(&mut s, "Extract[{1,2},{2},HoldAllComplete]", "8");
}

#[test]
fn structural_definition_hit_miss_and_complete_hold_barrier() {
    let mut s = Session::new_suspension_vm();
    check(&mut s, "Span[3]:=42", "Null");
    check(&mut s, "Span[Unevaluated[3]]", "42");
    check(&mut s, "Span[Unevaluated[4]]", "Span[Unevaluated[4]]");
    check(&mut s, "TagSetDelayed[t,HoldAll[t],8]", "Null");
    check(&mut s, "TagSetDelayed[t,HoldAllComplete[t],9]", "Null");
    check(&mut s, "HoldAll[t]", "8");
    check(&mut s, "HoldAllComplete[t]", "HoldAllComplete[t]");
    s.eval_request("Unprotect[HoldForm]").unwrap();
    check(&mut s, "HoldForm[2]=7", "7");
    check(&mut s, "HoldForm[2]", "7");
    check(&mut s, "HoldForm[InputString[]]", "HoldForm[InputString[]]");
}

#[derive(Default)]
struct Roots {
    prefix: usize,
    bytes: usize,
}
impl FrameRootVisitor for Roots {
    fn visit_expr(&mut self, e: &Expr) {
        self.prefix += usize::from(matches!(e, Expr::Atom(Atom::String(t)) if t == "reply-one"));
    }
    fn visit_symbol(&mut self, _: &Symbol) {}
    fn visit_vm_capacity(&mut self, n: usize, size: usize) {
        self.bytes += n * size;
    }
}

#[test]
fn build_slot_capacity_is_charged_even_before_the_first_operand() {
    let _stack = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let s = Session::new_suspension_vm();
    let mut m = ParkedMachine(Machine::new(&s, s.lower_text("HoldFirst[x,y]").unwrap()).unwrap());
    let mut before = Roots::default();
    m.trace_roots(&mut before);
    let block = &mut m.0.program.blocks[m.0.program.entry];
    let slots = block
        .iter_mut()
        .find_map(|i| match i {
            Instruction::Guest(Op::Build(_, _, slots)) => Some(slots),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        slots.as_slice(),
        [
            (CallArgumentMode::Hold, true),
            (CallArgumentMode::Evaluate, true)
        ]
    );
    let old = slots.capacity();
    slots.reserve_exact(23);
    let growth = (slots.capacity() - old) * size_of::<(CallArgumentMode, bool)>();
    let mut after = Roots::default();
    m.trace_roots(&mut after);
    assert!(growth > 0);
    assert_eq!(after.bytes, before.bytes + growth);
}

#[test]
fn evaluate_escape_keeps_one_prefix_across_step_second_read_and_cancel() {
    for cancel in [true, false] {
        let mut s = Session::new_suspension_vm();
        s.resource_limits.eval_memory_limit = Some(usize::MAX);
        let first = s.eval_request(r#"HoldForm[InputString["held"],Evaluate[InputString["one"]],Evaluate[InputString["two"]],Evaluate[done=3]]"#).unwrap_err();
        assert!(
            matches!(first.error, SessionRequestError::InputRequired {request} if request.prompt=="one")
        );
        s.vm_pause_handle().unwrap().request_pause();
        assert_eq!(
            s.resume_eval_request_with_input("reply-one")
                .unwrap_err()
                .error,
            SessionRequestError::Paused
        );
        let second = s.resume_paused_vm_request(false).unwrap_err();
        assert!(
            matches!(second.error, SessionRequestError::InputRequired {request} if request.prompt=="two")
        );
        assert_eq!(s.pending_vm_return_slots(), 1);
        let mut roots = Roots::default();
        s.pending_suspension
            .as_ref()
            .unwrap()
            .trace_frame_roots(&mut roots);
        assert_eq!(roots.prefix, 1);
        s.assert_maintained_memory_accounting();
        if cancel {
            s.request_cancel_handle().cancel();
        }
        let result = s.resume_eval_request_with_input("reply-two").unwrap();
        if cancel {
            assert_eq!(result.termination, Some(EvalTerminationReason::Cancelled));
            check(&mut s, "done", "done");
        } else {
            assert_eq!(
                result.value,
                s.lower_text(r#"HoldForm[InputString["held"],"reply-one","reply-two",3]"#)
                    .unwrap()
            );
            check(&mut s, "done", "3");
        }
        assert_eq!(s.engine.active_bytes(), 0);
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
            0
        );
        s.assert_maintained_memory_accounting();
    }
}

#[test]
fn a_parked_definition_miss_cannot_call_a_later_registration() {
    let mut s = Session::new_suspension_vm();
    check(&mut s, "Span[t_] /; InputString[]==\"hit\" := t", "Null");
    let wait = s.eval_request("Span[Unevaluated[wrote=3]]").unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "Span",
        "",
        |s, _, args| s.evaluate(args[0].clone()),
        MemoryGrowthContract::Delegated,
    ));
    let failure = s.resume_eval_request_with_input("miss").unwrap_err();
    assert!(
        matches!(failure.error,SessionRequestError::Other{message} if message.contains("stale VM binding for Span"))
    );
    check(&mut s, "wrote", "wrote");
}

#[test]
fn inherited_handlers_are_not_metadata_grants() {
    let mut s = Session::new_suspension_vm();
    s.register_builtin(BuiltinSpec::with_hold(
        "Hold",
        "",
        HoldAttribute::None,
        MemoryGrowthContract::NonAmplifying,
    ));
    let error = s.eval_request("Hold[wrote=1]").unwrap_err();
    assert!(
        matches!(error.error,SessionRequestError::Other{message} if message.contains("unsupported handler or attributes for Hold"))
    );
    check(&mut s, "wrote", "wrote");
}

#[test]
fn binding_change_revokes_the_parked_plan_but_a_fresh_override_owns_its_return() {
    let mut s = Session::new_suspension_vm();
    let wait = s
        .eval_request("HoldForm[Evaluate[InputString[]],Evaluate[wrote=1]]")
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    s.register_builtin(BuiltinSpec::ordinary_with_hold(
        "HoldForm",
        "",
        HoldAttribute::HoldAll,
        |s, _, args| s.evaluate(args[0].clone()),
        MemoryGrowthContract::Delegated,
    ));
    let error = s.resume_eval_request_with_input("obsolete").unwrap_err();
    assert!(
        matches!(&error.error,SessionRequestError::Other{message} if message.contains("stale VM binding for HoldForm")),
        "{error:?}"
    );
    check(&mut s, "wrote", "wrote");
    let wait = s.eval_request("HoldForm[InputString[]]").unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    assert_eq!(s.pending_vm_return_slots(), 1);
    assert_eq!(
        s.resume_eval_request_with_input("answer").unwrap().value,
        Expr::string("answer")
    );
    s.set_capability_policy(CapabilityPolicy::allow([]));
    let denied = s.eval_request("HoldAll[InputString[]]").unwrap();
    assert_eq!(denied.value, system_expr("$Failed"));
    assert_eq!(denied.messages.len(), 1);
    assert_eq!(denied.messages[0].tag, "sandbox");
}

mod release_hold;
