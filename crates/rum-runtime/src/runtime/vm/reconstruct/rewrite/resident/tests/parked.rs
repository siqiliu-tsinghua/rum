use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;
use crate::runtime::vm::guest::own_value;
use std::{fmt::Debug, rc::Rc};

fn owners(s: &Session) -> impl Debug + PartialEq + use<> {
    if s.current_memory_limit.is_some() {
        s.assert_maintained_memory_accounting();
    }
    let bytes: Vec<_> = MemoryOwner::ALL
        .iter()
        .map(|&o| (o.name(), s.walked_memory_owner_bytes(o)))
        .collect();
    (
        bytes,
        s.peak_memory_proxy_bytes.get(),
        s.stability_native_stack_poll_counter,
        (
            s.stable_symbol_cache.len(),
            s.stable_symbol_cache.capacity(),
        ),
        (
            s.call_stability_cache.len(),
            s.call_stability_cache.capacity(),
        ),
    )
}

fn active(m: &Machine, s: &Session, index: usize) -> impl Debug + PartialEq + use<> {
    assert!(s.engine.active_bytes() > 0);
    let callers: Vec<_> = m
        .frames
        .iter()
        .filter_map(|f| match f {
            Frame::Code(c) => Some((
                c.dispatch_position(),
                c.catch_return,
                c.base,
                c.trace_source.clone(),
                m.program.blocks[c.block].root.clone(),
            )),
            _ => None,
        })
        .collect();
    assert!(callers.iter().any(|c| c.1), "caller must catch Return");
    let Some(Frame::Reconstruct(c)) = m.frames.last() else {
        panic!("missing Scan")
    };
    let r = c.rewrite.as_ref().unwrap();
    let prefix: Vec<_> = (1..=index)
        .map(|n| (Expr::small_integer(n as i64), false))
        .collect();
    assert_eq!(r.completed, prefix);
    assert_eq!(m.values.first(), Some(&Expr::small_integer(73)));
    let capacities = [
        c.work.len(),
        c.work.capacity(),
        r.completed.capacity(),
        m.values.capacity(),
        m.frames.capacity(),
        m.program.temporaries.capacity(),
        m.program.blocks.capacity(),
    ];
    (
        owners(s),
        callers,
        capacities,
        m.program.watermark(),
        m.values.clone(),
    )
}

/// Meter a previously unobserved cursor, then take a real host breakpoint one
/// turn later. Inspect the active charge *before* the VM hands off its roots.
fn park(index: usize, ordinary: bool) -> (Session, impl Debug + PartialEq) {
    let mut s = session();
    s.eval_request("x=99; f[0]:=Block[{x=7},Return[{Replace[{1,2,3,4,5,6,7,8,9},z->0,{1}],x}]]")
        .unwrap();
    let live = Rc::new(RefCell::new(None));
    let snapshot = live.clone();
    let (wait, log) = observed(|| {
        with_turn_observer(
            Box::new(move |m, s| {
                stops::ordinary_at_options(m, ordinary);
                if pending(m) == Some((Turn::Reject, index)) {
                    stops::meter(s);
                }
                if pending(m) == Some((Turn::Finish, index)) {
                    assert_eq!(
                        own_value(s, Symbol::new("Global`", "x"))?,
                        Some(Expr::small_integer(7))
                    );
                    *snapshot.borrow_mut() = Some(active(m, s, index));
                    s.vm_pause_handle().unwrap().request_pause();
                }
                Ok(())
            }),
            || s.eval_request(r#"{73,f[0],InputString["after"],x}"#),
        )
    });
    let wait = wait.unwrap_err();
    assert_eq!(wait.error, SessionRequestError::Paused);
    assert_eq!(log.len(), if ordinary { 0 } else { 2 + 3 * index });
    assert_eq!(s.engine.active_bytes(), 0);
    assert!(s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension) > 0);
    let parked = owners(&s);
    (s, (wait, live.take().unwrap(), parked))
}

fn resume(mut s: Session) -> impl Debug + PartialEq {
    // No re-preparation of the rule behind the unissued Scan(1).
    let z = Symbol::new("Global`", "z");
    s.store_immediate_symbol_own_value(z, Expr::small_integer(8));
    s.set_attribute_set_for_symbol(z, AttributeSet::from_attribute(Attribute::Orderless));
    let wait = s.resume_paused_vm_request(false).unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("after")
        }
    );
    let input = owners(&s);
    let done = s.resume_eval_request_with_input("ok").unwrap();
    assert_eq!(
        done.value,
        s.lower_text(r#"{73,{{1,2,3,4,5,6,7,8,9},7},"ok",99}"#)
            .unwrap()
    );
    assert_eq!(
        s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
        0
    );
    let next = s.eval_request("{x,z}").unwrap();
    assert_eq!(next.value, s.lower_text("{99,8}").unwrap());
    (wait, input, done, next, owners(&s))
}

#[test]
fn a_parked_scan_keeps_its_prefix_charge_and_return_catch_on_smaller_resume_stack() {
    for index in [0, 4, 8] {
        let mut reference = None;
        for ordinary in [true, false] {
            let (s, before) = std::thread::Builder::new()
                .stack_size(8 << 20)
                .spawn(move || park(index, ordinary))
                .unwrap()
                .join()
                .unwrap();
            let after = std::thread::Builder::new()
                .stack_size(2 << 20)
                .spawn(move || resume(s))
                .unwrap()
                .join()
                .unwrap();
            if ordinary {
                reference = Some((before, after));
            } else {
                assert_eq!(Some((before, after)), reference);
            }
        }
    }
}
