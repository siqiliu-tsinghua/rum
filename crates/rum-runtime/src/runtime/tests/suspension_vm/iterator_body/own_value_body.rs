use super::*;
use crate::runtime::vm::{guest::own_value, machine::probe::with_turn_observer};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[test]
fn direct_own_value_bodies_read_in_place_for_counted_and_named_do() {
    let _entry = NativeStackEntry::enter();
    for source in ["Do[v,3]", "Do[v,{i,3}]"] {
        let mut s = session();
        s.eval_request("v=123; i=99").unwrap();
        let mut m = machine(&mut s, source, "v");
        let mark = m.program.watermark();
        assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
        assert_eq!(m.program.interior_advances, 2, "{source}");
        assert_eq!(m.program.body_deliveries, 3, "{source}");
        assert_eq!(counts(&m), (0, 0), "{source}");
        assert!(m.frames.is_empty());
        assert_eq!(m.program.watermark(), mark);
        assert_eq!(
            s.eval_request("{v,i}").unwrap().value,
            s.lower_text("{123,99}").unwrap()
        );
    }
}

#[test]
fn direct_own_value_body_rechecks_a_mutation_at_delivery() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    s.eval_request("v=123; i=99").unwrap();
    let v = *expr_as_symbol(&s.lower_text("v").unwrap()).unwrap();
    let mut m = machine(&mut s, "Do[v,{i,3}]", "v");
    let fired = Rc::new(Cell::new(false));
    let seen = fired.clone();
    let (result, prompts) = with_turn_observer(
        Box::new(move |m, s| {
            if !seen.get()
                && m.program.body_deliveries == 1
                && matches!(m.frames.last(), Some(Frame::Scope(scope)) if scope.parked_literal_delivery())
            {
                seen.set(true);
                s.store_immediate_symbol_own_value(
                    v,
                    Expr::call(system_expr("InputString"), vec![Expr::string("v?")]),
                );
            }
            Ok(())
        }),
        || {
            let mut prompts = Vec::new();
            loop {
                match m.run_until_input(&mut s) {
                    Ok(value) => break (value, prompts),
                    Err(EvalError::InputRequired { request }) => {
                        prompts.push(request.prompt);
                        m.values.push(s.resume_suspended_evaluation("z").unwrap());
                    }
                    Err(err) => panic!("unexpected {err:?}"),
                }
            }
        },
    );
    assert!(fired.get());
    assert_eq!(result, system_expr("Null"));
    assert_eq!(
        prompts,
        ["v?", "v?"],
        "each later trip re-evaluates the symbol"
    );
    assert_eq!(m.program.interior_advances, 1);
    assert!(m.frames.is_empty());
    assert_eq!(s.eval_request("i").unwrap().value, Expr::small_integer(99));
}

#[test]
fn non_immediate_guarded_and_dynamic_own_values_keep_the_ordinary_path() {
    let _entry = NativeStackEntry::enter();
    for (setup, source) in [
        ("v:=123", "Do[v,{i,3}]"),
        ("v=123/;True", "Do[v,{i,3}]"),
        ("v=123", "Block[{v=9}, Do[v,{i,3}]]"),
        ("v=123", "Table[v,{i,3}]"),
    ] {
        let mut s = session();
        s.eval_request(setup).unwrap();
        let mut m = machine(&mut s, source, "v");
        let expected = if source.starts_with("Table") {
            s.lower_text("{123,123,123}").unwrap()
        } else {
            system_expr("Null")
        };
        assert_eq!(
            m.run_until_input(&mut s).unwrap(),
            expected,
            "{setup} / {source}"
        );
        assert_eq!(m.program.interior_advances, 0, "{setup} / {source}");
        assert!(m.frames.is_empty());
    }
}

#[test]
fn direct_own_value_named_rearm_updates_the_iterator_binding_and_restores() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    s.eval_request("v=123; i=99").unwrap();
    let i = *expr_as_symbol(&s.lower_text("i").unwrap()).unwrap();
    let mut m = machine(&mut s, "Do[v,{i,3}]", "v");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    assert_eq!(
        with_turn_observer(
            Box::new(move |m, s| {
                if matches!(m.frames.last(), Some(Frame::Scope(scope)) if scope.parked_literal_delivery())
                {
                    record.borrow_mut().push(own_value(s, i)?);
                }
                Ok(())
            }),
            || m.run_until_input(&mut s),
        )
        .unwrap(),
        system_expr("Null")
    );
    assert_eq!(
        *seen.borrow(),
        [
            Some(Expr::small_integer(1)),
            Some(Expr::small_integer(2)),
            Some(Expr::small_integer(3))
        ]
    );
    assert_eq!(own_value(&s, i).unwrap(), Some(Expr::small_integer(99)));
}
