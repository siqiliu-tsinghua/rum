use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::machine::probe::POLL_HOOK;
use crate::runtime::{AttributeSet, test_builtins};

fn session() -> Session {
    let mut s = Session::new_suspension_vm();
    test_builtins::register_test_vm_template_builtins(&mut s);
    test_builtins::register_test_rewrite_builtins(&mut s);
    test_builtins::register_test_control_builtins(&mut s);
    test_builtins::register_test_arithmetic_builtins(&mut s);
    s
}

fn operand(width: usize) -> Expr {
    let name = Symbol::new("Global`", "gMicroWideMatcher");
    Expr::call(
        Expr::Atom(Atom::Symbol(name)),
        (1..=width).map(|n| Expr::small_integer(n as i64)).collect(),
    )
}

fn empty_machine(s: &Session) -> Machine {
    let mut m = Machine::new(s, Expr::small_integer(0)).unwrap();
    m.clear_frames();
    m
}

// Train the physical check by executing real bytecode on this thread with a
// tighter limit. The first call below must never be abbreviated.
fn calibrate(s: &mut Session) {
    EMITTER_HEADROOM.set(None);
    let limit = s.resource_limits.native_stack_limit;
    s.set_native_stack_limit(256 << 10);
    let mut m = empty_machine(s);
    m.push_expression(s, operand(4), false).unwrap();
    assert!(matches!(m.frames.last(), Some(Frame::Code(_))));
    assert_eq!(m.run_until_input(s).unwrap(), operand(4));
    s.set_native_stack_limit(limit);
}

#[test]
fn exact_panel_operands_enter_literal_and_skip_the_compiled_block() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    calibrate(&mut s);
    for width in [4, 800, 1600] {
        let expr = operand(width);
        let mut m = empty_machine(&s);
        m.program.observed_body = Some((expr.clone(), 0, 0));
        let mark = m.program.watermark();
        m.push_expression(&mut s, expr.clone(), false).unwrap();
        assert!(
            matches!(m.frames.last(),Some(Frame::Literal(Some(value))) if value==&expr),
            "width {width}: literal absent"
        );
        assert_eq!(m.run_until_input(&mut s).unwrap(), expr);
        assert_eq!(
            m.program.observed_body,
            Some((expr, 0, 0)),
            "compiled operand built or issued"
        );
        assert_eq!(m.program.watermark(), mark);
    }
}

fn declined(s: &mut Session, expr: Expr) {
    let mut m = empty_machine(s);
    m.push_expression(s, expr, false).unwrap();
    assert!(
        matches!(m.frames.last(), Some(Frame::Code(_))),
        "expected ordinary bytecode"
    );
}

#[test]
fn live_screen_rejects_attributes_definitions_and_dynamic_heads() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    calibrate(&mut s);
    let name = Symbol::new("Global`", "gMicroWideMatcher");
    let expr = operand(4);
    assert!(s.cached_expr_is_evaluation_stable(&expr));
    s.set_attribute_set_for_symbol(name, AttributeSet::from_attribute(Attribute::Orderless));
    assert!(!s.cached_expr_is_evaluation_stable(&expr));
    declined(&mut s, expr.clone());
    s.set_attribute_set_for_symbol(name, AttributeSet::empty());
    let old = s.push_dynamic_own_value_binding(name, None);
    declined(&mut s, expr.clone());
    s.truncate_dynamic_own_value_bindings(old);
    s.removed_symbols.insert(name);
    declined(&mut s, expr.clone());
    s.removed_symbols.remove(&name);
    s.declared_stubs.insert(name);
    declined(&mut s, expr.clone());
    s.declared_stubs.remove(&name);
    s.eval_request("gMicroWideMatcher[42] := 7").unwrap();
    assert!(
        s.cached_expr_is_evaluation_stable(&expr),
        "the shallow signature misses width four"
    );
    declined(&mut s, expr);
}

#[test]
fn computed_empty_and_non_machine_arguments_compile() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    calibrate(&mut s);
    for text in [
        "f[1][2]",
        "f[]",
        "f[x]",
        "f[1,x]",
        "f[9223372036854775808]",
        "f[\"x\"]",
        "f[{1,2}]",
    ] {
        let expr = s.lower_text(text).unwrap();
        declined(&mut s, expr);
    }
}

#[test]
fn checked_stack_and_observed_entries_compile() {
    let _entry = NativeStackEntry::enter();
    for mode in [
        "stack",
        "recursion",
        "meter",
        "time",
        "deadline",
        "trace",
        "monitor-callback",
        "profile",
        "step",
        "debugger",
        "pause",
    ] {
        let mut s = session();
        calibrate(&mut s);
        let mut m = empty_machine(&s);
        match mode {
            "stack" => s.set_native_stack_limit(128 << 10),
            "recursion" => {
                s.set_recursion_limit(1);
                m = Machine::new(&s, Expr::small_integer(0)).unwrap();
                m.push_expression(&mut s, Expr::small_integer(1), false)
                    .unwrap();
            }
            "meter" => {
                s.current_memory_limit = Some(usize::MAX);
                s.note_accounting_arm();
            }
            "deadline" => s.eval_deadline = Some(std::time::Instant::now()),
            "time" => s.current_time_deadline = Some(std::time::Instant::now()),
            "trace" => s.enable_tracing(true),
            "monitor-callback" => {
                s.push_accounted_monitor_scope(crate::runtime::MonitorScope {
                    display_expr: Expr::small_integer(1),
                    evaluation_monitor: Some(system_expr("Null")),
                    step_monitor: None,
                    last_display: None,
                });
                s.monitor_callbacks_enabled = false;
            }
            "profile" => m.program.profile = Some(Box::default()),
            "step" => s.engine.resume_step(true),
            "debugger" => drop(s.vm_pause_handle().unwrap()),
            "pause" => s.vm_pause_handle().unwrap().request_pause(),
            _ => unreachable!(),
        }
        m.push_expression(&mut s, operand(4), false).unwrap();
        assert!(
            matches!(m.frames.last(), Some(Frame::Code(_))),
            "{mode} entered literal"
        );
    }
}

#[test]
fn canonical_hold_is_hosted_and_escapes_decline() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    calibrate(&mut s);
    let held = Expr::call(system_expr("Hold"), vec![Expr::symbol("gMicroHeldValue")]);
    assert!(s.cached_expr_is_evaluation_stable(&held));
    let mut m = empty_machine(&s);
    m.push_expression(&mut s, held.clone(), false).unwrap();
    assert!(
        matches!(m.frames.last(), Some(Frame::Literal(Some(value))) if value == &held),
        "canonical Hold missed the hosted literal path"
    );
    assert_eq!(m.run_until_input(&mut s).unwrap(), held);

    for text in [
        "Hold[Sequence[1, 2], 3]",
        "Hold[Evaluate[1 + 1]]",
        "Hold[Unevaluated[1]]",
    ] {
        let expr = s.lower_text(text).unwrap();
        assert!(!s.cached_expr_is_evaluation_stable(&expr), "{text}");
        declined(&mut s, expr);
    }

    let hold = Symbol::system("Hold");
    let default_attrs = s.attribute_set_for_symbol(&hold);
    s.set_attribute_set_for_symbol(hold, AttributeSet::empty());
    assert!(!s.cached_expr_is_evaluation_stable(&held));
    declined(&mut s, held.clone());
    s.set_attribute_set_for_symbol(hold, default_attrs);
    assert!(s.cached_expr_is_evaluation_stable(&held));
}

#[test]
fn delivery_rechecks_a_new_rule_that_asks_for_input() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    calibrate(&mut s);
    let expr = operand(4);
    let mut m = empty_machine(&s);
    m.push_expression(&mut s, expr.clone(), false).unwrap();
    assert!(matches!(m.frames.last(), Some(Frame::Literal(Some(_)))));
    s.eval_request(r#"gMicroWideMatcher[1,2,3,4]:=InputString["changed"]"#)
        .unwrap();
    assert!(
        matches!(m.run_until_input(&mut s),Err(EvalError::InputRequired {request}) if request.prompt=="changed"),
        "stale literal bypassed the new RHS"
    );
    m.values
        .push(s.resume_suspended_evaluation("answer").unwrap());
    assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::string("answer"));
    s.queue_input_response("next");
    assert_eq!(
        s.eval_request("gMicroWideMatcher[1,2,3,4]").unwrap().value,
        Expr::string("next")
    );
}

mod accounting;
mod observation;
mod stack;
mod stops;
