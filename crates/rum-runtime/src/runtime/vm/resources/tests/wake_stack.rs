//! Cross the physical threshold on a fresh thread at a shallow guest
//! expression. Vary only native caller space, then reuse the same thread.
use super::*;

const LIMIT: usize = 256 << 10;

struct Reply<'a>(&'a Cell<bool>);
impl From<Reply<'_>> for String {
    fn from(reply: Reply<'_>) -> Self {
        reply.0.set(true);
        "consumed".into()
    }
}

#[inline(never)]
fn consume<const BYTES: usize>(s: &mut Session, over: bool) {
    let mut caller = [0_u8; BYTES];
    std::hint::black_box(&mut caller);
    // A real native allocation brackets the same wake, with no additional
    // VM frames. Verify the measurement before observing delivery.
    assert_eq!(s.native_stack_budget_exhausted(), over);
    let read = Cell::new(false);
    let result = s.resume_eval_request_with_input(Reply(&read)).unwrap();
    std::hint::black_box(&mut caller);
    assert_eq!(
        result.termination,
        over.then_some(EvalTerminationReason::StackLimit)
    );
    assert_eq!(
        read.get(),
        !over,
        "reply conversion ran past the physical limit"
    );
    if !over {
        assert_eq!(result.value, Expr::string("consumed"));
    }
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.engine.active_bytes(), 0);
    assert_eq!(s.evaluation_depth.get(), 0);
    println!(
        "native caller={BYTES} limit={LIMIT} converted={} termination={:?}",
        read.get(),
        result.termination
    );
}

#[test]
fn a_smaller_wake_stack_checks_real_headroom_before_conversion_and_rearms() {
    for meter in [false, true] {
        let mut s = std::thread::Builder::new()
            .stack_size(8 << 20)
            .spawn(move || {
                let mut s = Session::new_suspension_vm();
                s.resource_limits.eval_memory_limit = meter.then_some(usize::MAX);
                s.set_native_stack_limit(LIMIT);
                let wait = s.eval_request(r#"InputString["amount"]"#).unwrap_err();
                assert_eq!(
                    wait.error,
                    SessionRequestError::InputRequired {
                        request: RuntimeInputRequest::new("amount")
                    }
                );
                s
            })
            .unwrap()
            .join()
            .unwrap();
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                let _entry = NativeStackEntry::enter();
                consume::<{ 2 * LIMIT }>(&mut s, true);
                s.eval_request(r#"InputString["amount"]"#).unwrap_err();
                assert_eq!(s.pending_input_request().unwrap().prompt, "amount");
                consume::<64>(&mut s, false);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
