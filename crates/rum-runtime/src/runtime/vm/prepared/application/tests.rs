use super::*;
use crate::runtime::{
    EvalTerminationReason, SessionRequestError, debug_tools::resources::MemoryOwner,
    native_stack_guard::NativeStackEntry,
};

#[derive(Default)]
struct Roots {
    exprs: Vec<Expr>,
    bytes: usize,
}
impl FrameRootVisitor for Roots {
    fn visit_expr(&mut self, e: &Expr) {
        self.exprs.push(e.clone());
    }
    fn visit_symbol(&mut self, _: &Symbol) {}
    fn visit_vm_capacity(&mut self, slots: usize, size: usize) {
        self.bytes += slots * size;
    }
}

#[test]
fn captured_binders_with_the_same_spelling_keep_both_identities_on_wake() {
    for cancel in [false, true] {
        let mut s = Session::new_suspension_vm();
        s.resource_limits.eval_memory_limit = Some(usize::MAX);
        let [a, b] =
            [17, 18].map(|id| Expr::Atom(Atom::Symbol(Symbol::with_identity("Global`", "v", id))));
        let function = Expr::call(
            system_expr("Function"),
            vec![
                Expr::call(system_expr("List"), vec![a.clone(), b.clone()]),
                Expr::call(system_expr("HoldComplete"), vec![b, a]),
                system_expr("HoldFirst"),
            ],
        );
        let expr = Expr::call(
            function.clone(),
            vec![
                s.lower_text(r#"Evaluate[InputString["first"]]"#).unwrap(),
                s.lower_text(r#"InputString["second"]"#).unwrap(),
            ],
        );
        let first = s.eval_expr_request(expr).unwrap_err();
        assert!(
            matches!(first.error,SessionRequestError::InputRequired {request} if request.prompt=="first")
        );
        let second = s.resume_eval_request_with_input("reply-one").unwrap_err();
        assert!(
            matches!(second.error,SessionRequestError::InputRequired {request} if request.prompt=="second")
        );
        let mut roots = Roots::default();
        s.pending_suspension
            .as_ref()
            .unwrap()
            .trace_frame_roots(&mut roots);
        assert!(roots.exprs.contains(&function));
        assert_eq!(
            roots
                .exprs
                .iter()
                .filter(|e| **e == Expr::string("reply-one"))
                .count(),
            1
        );
        assert_eq!(s.pending_vm_return_slots(), 1);
        s.assert_maintained_memory_accounting();
        if cancel {
            s.request_cancel_handle().cancel();
        }
        let done = s.resume_eval_request_with_input("reply-two").unwrap();
        if cancel {
            assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        } else {
            assert_eq!(
                done.value,
                s.lower_text(r#"HoldComplete["reply-two","reply-one"]"#)
                    .unwrap()
            );
        }
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
            0
        );
        assert_eq!(s.engine.active_bytes(), 0);
        s.assert_maintained_memory_accounting();
    }
}

#[test]
fn application_storage_and_restoration_follow_a_suspended_subvalue_miss() {
    let _stack = NativeStackEntry::enter();
    let mut s = Session::new_suspension_vm();
    s.eval_request(r#"h[0][x_,y_] /; Input["guard"] := 17"#)
        .unwrap();
    let source = s
        .lower_text(r#"h[0][Unevaluated[wrote=3],InputString["operand"]]"#)
        .unwrap();
    let mut m = Machine::new(&s, source).unwrap();
    assert!(
        matches!(m.run_until_input(&mut s),Err(EvalError::InputRequired{request}) if request.prompt=="operand")
    );
    let p = m
        .frames
        .iter_mut()
        .find_map(|f| match f {
            Frame::Prepared(p) if p.apply.is_some() => Some(p),
            _ => None,
        })
        .unwrap();
    let mut charged = Roots::default();
    p.visit_capacity(&mut charged);
    let saved = p.apply.take().unwrap();
    let mut bare = Roots::default();
    p.visit_capacity(&mut bare);
    assert_eq!(charged.bytes - bare.bytes, size_of::<Application>());
    p.apply = Some(saved);
    m.values.push(s.resume_suspended_evaluation("arg").unwrap());
    assert!(
        matches!(m.run_until_input(&mut s),Err(EvalError::InputRequired{request}) if request.prompt=="guard")
    );
    let c = m
        .frames
        .iter_mut()
        .find_map(|f| match f {
            Frame::Reconstruct(c) if c.application.is_some() => Some(c),
            _ => None,
        })
        .unwrap();
    let wrapper = s.lower_text("Unevaluated[wrote=3]").unwrap();
    let mut charged = Roots::default();
    c.visit_capacity(&mut charged);
    c.trace_roots(&mut charged);
    let saved = c.application.take().unwrap();
    let mut bare = Roots::default();
    c.visit_capacity(&mut bare);
    c.trace_roots(&mut bare);
    assert_eq!(charged.bytes - bare.bytes, size_of::<Application>());
    assert!(charged.exprs.contains(&wrapper));
    assert!(!bare.exprs.contains(&wrapper));
    c.application = Some(saved);
    m.values
        .push(s.resume_suspended_evaluation("False").unwrap());
    // The operand changed to "arg", so fixed point visits this candidate
    // again. Only the guard can re-run, never the operand or the store.
    assert!(
        matches!(m.run_until_input(&mut s),Err(EvalError::InputRequired{request}) if request.prompt=="guard")
    );
    m.values
        .push(s.resume_suspended_evaluation("False").unwrap());
    assert_eq!(
        m.run_until_input(&mut s).unwrap(),
        s.lower_text(r#"h[0][Unevaluated[wrote=3],"arg"]"#).unwrap()
    );
    assert_eq!(
        s.eval_request("wrote").unwrap().value,
        Expr::symbol("wrote")
    );
}

#[test]
fn revisits_budget_a_changed_answer_even_when_its_next_check_is_stable() {
    for limit in [2, 3] {
        let mut s = Session::new_suspension_vm();
        s.eval_request(r#"h[0][x_] /; Input["guard"] := 17"#)
            .unwrap();
        s.set_evaluation_pass_limit(limit);
        let mut result = s.eval_request(r#"h[0][InputString["operand"]]"#);
        for (prompt, reply) in [("operand", "arg"), ("guard", "False"), ("guard", "True")] {
            let wait = result.unwrap_err();
            assert!(
                matches!(&wait.error,SessionRequestError::InputRequired{request} if request.prompt==prompt),
                "{wait:?}"
            );
            result = s.resume_eval_request_with_input(reply);
        }
        let done = result.unwrap();
        if limit == 2 {
            assert_eq!(
                done.value.to_string(),
                r#"TerminatedEvaluation["IterationLimit"]"#
            );
            assert!(
                done.messages
                    .iter()
                    .any(|m| m.symbol == "General" && m.tag == "passlim")
            );
        } else {
            assert_eq!(done.value, Expr::small_integer(17));
            assert!(done.messages.is_empty());
        }
    }
}

#[test]
fn the_operand_range_parks_with_preparation_and_closes_before_the_body() {
    use crate::runtime::profiling::tests::engine_support;
    let row = || {
        let rows = Session::logical_profile_test_rows();
        rows.iter()
            .find(|(key, _)| key.contains("prepare_arguments.total"))
            .map(|(_, r)| (r[0], r[1], r[8], r[9]))
    };
    for (source, abandon) in [
        ("Function[x,InputString[]][InputString[]]", true),
        ("Function[x,InputString[]][InputString[]]", false),
        ("f[InputString[]]", true),
        ("f[InputString[]]", false),
    ] {
        let mut s = Session::new_suspension_vm();
        if source.starts_with('f') {
            s.eval_request("f=Function[x,InputString[]]").unwrap();
        }
        let _enabled = engine_support::enabled();
        // Zero-argument reads contribute no operand range of their own.
        let wait = s.eval_request(source).unwrap_err();
        assert!(matches!(
            wait.error,
            SessionRequestError::InputRequired { .. }
        ));
        assert_eq!(row(), Some((0, 0, 0, 1)), "{source}");
        if abandon {
            drop(s);
            assert_eq!(row(), Some((1, 0, 1, 0)));
        } else {
            let body = s.resume_eval_request_with_input("arg").unwrap_err();
            assert!(matches!(
                body.error,
                SessionRequestError::InputRequired { .. }
            ));
            assert_eq!(row(), Some((1, 1, 0, 0)));
            assert_eq!(
                s.resume_eval_request_with_input("body").unwrap().value,
                Expr::string("body")
            );
            assert_eq!(row(), Some((1, 1, 0, 0)));
        }
        Session::logical_profile_test_assert_quiescent();
    }
    // A compact Call has *already* run the literal operand range. Its
    // reheading child carries locals, not another source operand extent.
    for source in ["f[1]", r#"f["a","b"]"#] {
        let mut s = Session::new_suspension_vm();
        s.eval_request("f=Function[x,InputString[]]").unwrap();
        let _enabled = engine_support::enabled();
        let body = s.eval_request(source).unwrap_err();
        assert!(matches!(
            body.error,
            SessionRequestError::InputRequired { .. }
        ));
        assert_eq!(row(), Some((1, 1, 0, 0)), "{source}");
        assert_eq!(
            s.resume_eval_request_with_input("body").unwrap().value,
            Expr::string("body")
        );
        assert_eq!(row(), Some((1, 1, 0, 0)), "{source}");
        Session::logical_profile_test_assert_quiescent();
    }
}

#[test]
fn a_new_hold_after_a_read_cannot_reuse_the_inflight_plan() {
    for source in [
        r#"f[InputString["first"],late=7]"#,
        // Ordinary nested data can stay inline. A direct escape must use
        // the cursor and keep its own live guard until lookup consumes it.
        r#"f[0][InputString["first"],late=7]"#,
        r#"f[0][Unevaluated[early=1],InputString["first"],late=7]"#,
    ] {
        let mut s = Session::new_suspension_vm();
        let first = s.eval_request(source).unwrap_err();
        assert!(
            matches!(first.error,SessionRequestError::InputRequired {request} if request.prompt=="first")
        );
        let attr = if source.starts_with("f[0]") {
            Attribute::SubValuesHoldAll
        } else {
            Attribute::HoldRest
        };
        s.set_attribute_set_for_symbol(
            Symbol::new("Global`", "f"),
            AttributeSet::from_attribute(attr),
        );
        let failure = s.resume_eval_request_with_input("resume").unwrap_err();
        assert!(
            matches!(failure.error,SessionRequestError::Other{ref message} if message.contains("stale VM argument preparation for f")),
            "{failure:?}"
        );
        assert_eq!(
            s.eval_request("early").unwrap().value,
            Expr::symbol("early")
        );
        assert_eq!(s.eval_request("late").unwrap().value, Expr::symbol("late"));
        let fresh = if attr == Attribute::HoldRest {
            "f[1,late=7]"
        } else {
            "f[0][1,late=7]"
        };
        assert_eq!(
            s.eval_request(fresh).unwrap().value,
            s.lower_text(fresh).unwrap()
        );
        assert_eq!(s.eval_request("late").unwrap().value, Expr::symbol("late"));
    }
}
