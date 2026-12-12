use super::*;
use crate::runtime::debug_tools::resources::vm_payload_bytes;
use rum_core::SharedExpr;
use std::rc::Rc;

#[test]
#[cfg(target_pointer_width = "64")]
fn the_domain_tag_fits_the_existing_parked_charge() {
    assert_eq!(
        (size_of::<Rewrite>(), size_of::<Task>(), size_of::<Work>()),
        (112, 96, 368)
    );
}

#[test]
fn every_leaf_keeps_the_generic_cursor_roots_and_capacity_schedule() {
    let _entry = NativeStackEntry::enter();
    let mut reference = None;
    for ordinary in [true, false] {
        let mut s = session();
        let source = "{73,Replace[{5,4,3,2,1,0,9,8,7},z->0,{1}]}";
        let schedule = Rc::new(RefCell::new(Vec::new()));
        let record = schedule.clone();
        let mut root = None;
        let (value, log) = observed(|| {
            with_turn_observer(
                Box::new(move |m, s| {
                    stops::ordinary_at_options(m, ordinary);
                    let Some(Frame::Reconstruct(c)) = m.frames.last() else {
                        return Ok(());
                    };
                    let Some(r) = &c.rewrite else { return Ok(()) };
                    match c.work.last() {
                        Some(Work::Rewrite(Task::Visit(original, 0))) => {
                            root = Some(original.clone())
                        }
                        Some(Work::Rewrite(Task::Finish)) => {
                            // The Build elides a wholly unchanged suffix by returning
                            // the very same two compound owners, not just equal data.
                            let (
                                Some(Expr::Call { head: h, args: a }),
                                [(Expr::Call { head: j, args: b }, false)],
                            ) = (&root, r.completed.as_slice())
                            else {
                                panic!("missing unchanged root")
                            };
                            assert!(SharedExpr::ptr_eq(h, j) && SharedArgs::ptr_eq(a, b));
                        }
                        _ => (),
                    }
                    if let Some((turn @ (Turn::Visit | Turn::Reject | Turn::Finish), index)) =
                        pending(m)
                    {
                        let bytes = vm_payload_bytes(|v| {
                            c.trace_roots(v);
                            c.visit_capacity(v);
                        });
                        record.borrow_mut().push((
                            turn,
                            index,
                            POLLS.get(),
                            bytes,
                            (c.work.len(), c.work.capacity(), r.completed.capacity()),
                            r.completed.clone(),
                            m.values.clone(),
                            m.program.watermark(),
                            s.stability_native_stack_poll_counter,
                        ));
                    }
                    Ok(())
                }),
                || run(&mut s, source),
            )
        });
        let rows = schedule.take();
        assert_eq!(value, s.lower_text("{73,{5,4,3,2,1,0,9,8,7}}").unwrap());
        assert_eq!(log.len(), if ordinary { 0 } else { 28 });
        assert_eq!(rows.len(), 27);
        assert_eq!(s.rewrite_rebuilds_elided, 1);
        if ordinary {
            reference = Some(rows);
        } else {
            assert_eq!(Some(rows), reference);
        }
    }
}
