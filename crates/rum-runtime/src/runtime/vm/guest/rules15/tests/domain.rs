use super::*;

#[test]
fn shallow_domain_checks_both_the_emitter_and_the_deepest_dispatch_turn() {
    let _entry = NativeStackEntry::enter();
    for (frames, inline, recursion, bytes, admit) in [
        (24, 8, 512, 4 << 20, true),
        (25, 8, 512, 4 << 20, false),
        (24, 9, 512, 4 << 20, false),
        (1, 0, 511, 4 << 20, false),
        (1, 0, 512, 511 << 10, false),
        (1, 0, 512, 768 << 10, true),
    ] {
        let (mut s, val) = fixture(1);
        let mut m = Machine::new(&s, Expr::small_integer(0)).unwrap();
        m.frames.resize_with(frames, || Frame::Literal(None));
        m.program.max_inline_depth = inline;
        s.set_recursion_limit(recursion);
        s.set_native_stack_limit(bytes);
        assert_eq!(
            m.read_rules15(&mut s, g(), &val).unwrap(),
            admit,
            "frames={frames} inline={inline} recursion={recursion} bytes={bytes}"
        );
    }
    // Nineteen delayed callers select g with 20 live frames. Its Prepared
    // reaches 22 (40 logical levels). In debug builds the ordinary dispatcher
    // can refuse this turn even with 512 KiB of physical emitter headroom.
    use crate::runtime::EvalTerminationReason::{RecursionLimit, StackLimit};
    let mut defs = String::from("q0:=g");
    for i in 1..19 {
        defs.push_str(&format!(";q{i}:=q{}", i - 1));
    }
    let native_edge = 40 * (if cfg!(debug_assertions) { 37 } else { 14 }) * 512 + 9 * 1024;
    for (bytes, recursion, stop) in [
        (native_edge - 1, 512, Some(StackLimit)),
        (native_edge, 512, None),
        (4 << 20, 40, Some(RecursionLimit)),
        (4 << 20, 41, None),
    ] {
        let mut reference = None;
        for ordinary in [true, false] {
            let (mut s, val) = fixture(1);
            s.eval_request(&defs).unwrap();
            let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
            s.set_native_stack_limit(bytes);
            s.set_recursion_limit(recursion);
            let response = s.eval_request("q18").unwrap();
            assert_eq!(
                response.termination, stop,
                "native={bytes} recursion={recursion} ordinary={ordinary}"
            );
            if stop.is_none() {
                assert_eq!(response.value, val);
            }
            let next = s.eval_request("g").unwrap();
            assert_eq!(next.value, val);
            if ordinary {
                reference = Some((response, next));
            } else {
                assert_eq!(Some((response, next)), reference);
            }
        }
    }
}

#[test]
fn observers_receive_unissued_original_code_with_the_callers_prefix() {
    let _entry = NativeStackEntry::enter();
    for mode in [
        "debugger", "pause", "step", "trace", "monitor", "profile", "meter", "time", "deadline",
    ] {
        let (mut s, val) = fixture(3);
        let mut m = Machine::new(&s, Expr::small_integer(0)).unwrap();
        m.values.push(Expr::small_integer(73));
        match mode {
            "debugger" => drop(s.vm_pause_handle().unwrap()),
            "pause" => s.vm_pause_handle().unwrap().request_pause(),
            "step" => s.engine.resume_step(true),
            "trace" => s.enable_tracing(true),
            "monitor" => {
                s.push_accounted_monitor_scope(crate::runtime::MonitorScope {
                    display_expr: Expr::small_integer(1),
                    evaluation_monitor: Some(system_expr("Null")),
                    step_monitor: None,
                    last_display: None,
                });
                s.monitor_callbacks_enabled = false;
            }
            "profile" => m.program.profile = Some(Box::default()),
            "meter" => {
                s.current_memory_limit = Some(usize::MAX);
                s.note_accounting_arm();
            }
            "time" => s.current_time_deadline = Some(std::time::Instant::now()),
            "deadline" => s.eval_deadline = Some(std::time::Instant::now()),
            _ => unreachable!(),
        }
        m.program.observed_body = Some((val.clone(), 0, 0));
        m.push_own_value(&mut s, g(), val.clone()).unwrap();
        assert_eq!(
            m.program.observed_body,
            Some((val.clone(), 1, 0)),
            "{mode}: original body not emitted once"
        );
        let Some(Frame::Code(c)) = m.frames.last() else {
            panic!("{mode}: expected unissued Code")
        };
        assert_eq!(
            (c.pc, c.last_pc, c.next_completion, c.base, c.catch_return),
            (0, 0, 0, 1, false)
        );
        assert_eq!(m.program.blocks[c.block].root.as_ref(), Some(&val));
        assert_eq!(
            m.program.blocks[c.block].completions.last().unwrap().2.expr,
            Expr::Atom(Atom::Symbol(g()))
        );
        assert_eq!(m.values, [Expr::small_integer(73)]);
    }
}

#[test]
fn changed_list_or_rule_attributes_compile_the_original_body_once() {
    let _entry = NativeStackEntry::enter();
    for head in ["List", "Rule"] {
        let (mut s, val) = fixture(3);
        let mut m = Machine::new(&s, Expr::small_integer(0)).unwrap();
        m.push_own_value(&mut s, g(), val.clone()).unwrap();
        assert_eq!(m.values.pop(), Some(val.clone()));
        let sym = Symbol::system(head);
        s.set_attribute_set_for_symbol(
            sym,
            s.attribute_set_for_symbol(&sym).with(Attribute::HoldAll),
        );
        m.program.observed_body = Some((val.clone(), 0, 0));
        m.push_own_value(&mut s, g(), val.clone()).unwrap();
        assert_eq!(
            m.program.observed_body,
            Some((val, 1, 0)),
            "stale {head}: expected one unissued original block"
        );
    }
}

#[test]
fn cycle_key_is_retired_without_releasing_its_caller() {
    let _entry = NativeStackEntry::enter();
    for occupied in [false, true] {
        let (mut s, val) = fixture(3);
        let mut m = Machine::new(&s, Expr::small_integer(0)).unwrap();
        let epoch = s.evaluation_epoch;
        let caller = Expr::symbol("parent");
        if occupied {
            m.active_evaluations
                .enter(1, epoch, caller.clone())
                .unwrap();
        }
        for _ in 0..2 {
            assert!(m.read_rules15(&mut s, g(), &val).unwrap());
            assert_eq!(
                m.active_evaluations.is_empty(),
                !occupied,
                "leaked or prematurely retired cycle key"
            );
        }
        if occupied {
            assert!(matches!(
                m.active_evaluations.enter(2, epoch, caller),
                Err(EvalError::EvaluationCycleDetected { .. })
            ));
        }
        m.active_evaluations
            .enter(1, epoch, Expr::Atom(Atom::Symbol(g())))
            .unwrap();
        assert!(matches!(
            m.read_rules15(&mut s, g(), &val),
            Err(EvalError::EvaluationCycleDetected { .. })
        ));
    }
}

#[test]
fn a_real_input_continuation_rechecks_headroom_on_a_smaller_thread() {
    use std::cell::Cell;
    use std::rc::Rc;
    let (mut s, val)=std::thread::Builder::new().stack_size(8<<20).spawn(|| {
        let (mut s,val)=fixture(3);
        let parked=s.eval_request(r#"g;InputString["move"];g"#).unwrap_err();
        assert!(matches!(parked.error,SessionRequestError::InputRequired{request} if request.prompt=="move"));
        (s,val)
    }).unwrap().join().unwrap();
    std::thread::Builder::new().stack_size(2<<20).spawn(move || {
        s.set_native_stack_limit(512<<10);
        let builds=Rc::new(Cell::new(0)); let count=builds.clone(); let target=val.clone();
        let result=with_turn_observer(Box::new(move |m,_| {
            if matches!(m.frames.last(), Some(Frame::Code(c)) if c.pc==0 && m.program.blocks[c.block].root.as_ref()==Some(&target)) {count.set(count.get()+1);}
            Ok(())
        }), || s.resume_eval_request_with_input("ok"));
        assert_eq!(result.unwrap().value,val); assert_eq!(builds.get(),1,"used stale headroom while resumed");
        assert_eq!(s.eval_request("g").unwrap().value,val);
    }).unwrap().join().unwrap();
}
