//! Inspect the real operand on the first VM turn after Build. The plan must
//! have gone away and exactly the transferred List must now be a VM root.
use super::*;
use crate::runtime::{EvalError, vm::machine::probe::with_turn_observer};
use std::{cell::Cell, rc::Rc};

#[test]
fn published_vector_becomes_a_single_live_operand() {
    let text = "x".repeat(4096);
    let request =
        format!(r#"MemoryConstrained[Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}],{HIGH},blocked]"#);
    let mut session = Session::new();
    let observed = Rc::new(Cell::new(None));
    let seen = observed.clone();
    let (out, log) = with_turn_observer(
        Box::new(move |machine, s| {
            if seen.get().is_some() {
                return Ok(());
            }
            let mut published = None;
            record::current(|log| {
                let Some(event) = log.events.last() else {
                    return;
                };
                if event.action == Action::Return && event.key.name == Symbol::system("Extract") {
                    assert_eq!(log.events[event.at - 1].action, Action::Release);
                    assert_eq!(log.events[event.at - 2].action, Action::Plan(Step::End));
                    published = log.events.iter().find_map(|e| match e.action {
                        Action::Plan(Step::Live(_, buf)) => Some(buf),
                        _ => None,
                    });
                }
            });
            let Some(buffer) = published else {
                return Ok(());
            };
            let value = machine.values.last().unwrap();
            let Expr::Call { args, .. } = value else {
                panic!("missing transferred operand")
            };
            assert_eq!(args.as_ptr() as usize, buffer.address);
            assert_eq!(args.capacity(), buffer.capacity);
            let w = weight(value);
            assert_eq!(w, 75 + 3 * (32 + 4096));
            assert_eq!(s.retained_admission_bytes(), Some(0));
            assert_eq!(s.active_memory_limit(), Some(HIGH));

            // Exercise the turn's real charge on both sides of the boundary.
            // Keep the operand slot allocated while isolating its contents.
            machine.charge_active(s, 0)?;
            let full = s.checkpoint_memory_proxy_bytes().unwrap();
            let value = machine.values.pop().unwrap();
            machine.charge_active(s, 0)?;
            let without = s.checkpoint_memory_proxy_bytes().unwrap();
            assert_eq!(full - without, w);
            machine.values.push(value);
            for cap in [full - 1, full, full + 1] {
                s.current_memory_limit = Some(cap);
                let result = machine.charge_active(s, 0);
                if cap < full {
                    assert!(matches!(
                        result,
                        Err(EvalError::MemoryConstraintExceeded { limit }) if limit == cap
                    ));
                } else {
                    result?;
                }
                assert_eq!(occurrence::session_breakdown(s).total(), Bytes::Exact(full));
            }
            s.current_memory_limit = Some(HIGH);
            seen.set(Some((without, w, full)));
            Ok(())
        }),
        || observe(&mut session, &request),
    );
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
    let (before, w, full) = observed.get().unwrap();
    println!("operand absent={before} W={w} S={full} retained=0");
    let out = out.unwrap();
    assert!(out.messages.is_empty());
    assert_eq!(weight(&out.value), w);
    assert!(session.active_memory_limit().is_none());
}
