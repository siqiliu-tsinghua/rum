//! Two waits in Get. Vary only the emitting tag.
//! Definitions, loader snapshots and source lengths match.
use super::*;
use crate::runtime::debug_tools::resources::{MemoryOwner, occurrence::Bytes};

const EXTRA: usize = 131_072;
const HIGH: usize = 100_000_000;

#[derive(Debug)]
struct Samples {
    entry: usize,
    parked: [usize; 2],
    saved: [usize; 2],
    awake: [usize; 2],
    done: usize,
    released: usize,
    effect: String,
}

fn run(long: bool, prior_form: bool, armed: bool, limit: usize) -> Samples {
    let tag = if long { "b" } else { "a" };
    let separator = if prior_form { "\n" } else { ";" };
    let script = format!(
        concat!(
            "Message[Global`g::{}]{}enter=MemoryInUse[];",
            r#"InputString["one"];first=MemoryInUse[];"#,
            "verdict=MemoryConstrained[marker=1,{},blocked];",
            r#"InputString["two"];second=MemoryInUse[];77"#,
        ),
        tag, separator, limit
    );
    let mut s = session(&[("Messages.rum", &script)]);
    let text = "x".repeat(EXTRA + 1);
    s.eval_request(&format!(r#"Global`g::a="x";Global`g::b="{text}""#))
        .unwrap();
    let source = if armed {
        r#"MemoryConstrained[Get["Messages`"],100000000,blocked]"#
    } else {
        r#"Get["Messages`"]"#
    };
    let mut parked = [0; 2];
    let mut saved = [0; 2];
    for (i, prompt) in ["one", "two"].into_iter().enumerate() {
        let wait = if i == 0 {
            s.eval_request(source)
        } else {
            s.resume_eval_request_with_input("ok")
        }
        .unwrap_err();
        assert!(matches!(
            wait.error,
            SessionRequestError::InputRequired { request } if request.prompt == prompt
        ));
        assert_eq!(wait.messages.len(), 1);
        assert_eq!(wait.messages[0].tag, tag);
        assert_eq!(
            wait.messages[0].text.len(),
            if long { EXTRA + 1 } else { 1 }
        );
        // This nonempty session owner is displaced on the *next* wake.
        assert_eq!(s.last_message_list, wait.messages);
        assert!(s.handled_non_loader_eval_errors.is_empty());
        assert_eq!(s.current_memory_limit, armed.then_some(HIGH));
        assert_eq!(s.engine.active_bytes(), 0);
        assert_eq!(s.retained_admission_bytes(), Some(0));
        parked[i] = s.current_memory_proxy_bytes_for_test();
        saved[i] = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
        if armed {
            assert_eq!(s.checkpoint_memory_proxy_bytes(), Some(parked[i]));
        }
    }
    let result = s.resume_eval_request_with_input("ok").unwrap();
    assert_eq!(result.value, Expr::small_integer(77));
    assert_eq!(result.messages.len(), 1);
    assert_eq!(s.last_message_list, result.messages);
    assert_eq!(s.retained_admission_bytes(), Some(0));
    assert_eq!(s.engine.active_bytes(), 0);
    let done = s.current_memory_proxy_bytes_for_test();
    let Expr::Call { args, .. } = s.eval_request("{enter,first,second}").unwrap().value else {
        panic!("expected three guest observations")
    };
    let sample = |i: usize| expr_as_non_negative_usize(&args[i]).unwrap();
    assert!(s.last_message_list.is_empty());
    let released = s.current_memory_proxy_bytes_for_test();
    let effect = s
        .eval_request("{verdict,marker}")
        .unwrap()
        .value
        .to_string();
    idle(&mut s);
    let samples = Samples {
        entry: sample(0),
        parked,
        saved,
        awake: [sample(1), sample(2)],
        done,
        released,
        effect,
    };
    eprintln!("long={long} prior_form={prior_form} armed={armed} L={limit} {samples:?}");
    samples
}

#[test]
fn get_keeps_the_displaced_message_list_through_both_wakes() {
    for armed in [true, false] {
        let short = run(false, false, armed, HIGH);
        let long = run(true, false, armed, HIGH);
        // One live log. Each pause adds the public list and pending report.
        // On wake the report moves to R, the displaced list stays in S.
        assert_eq!(long.entry, short.entry + EXTRA);
        assert_eq!(long.saved, short.saved);
        assert_eq!(long.parked, short.parked.map(|n| n + 3 * EXTRA));
        assert_eq!(long.awake, short.awake.map(|n| n + 2 * EXTRA));
        assert_eq!(long.done, short.done + EXTRA);
        assert_eq!(long.released, short.released);
    }
}

#[test]
fn get_prices_a_saved_previous_form_separately_at_each_wait() {
    let short = run(false, true, true, HIGH);
    let long = run(true, true, true, HIGH);
    // In a separate form the guest also saves its own copy of the list.
    assert_eq!(long.entry, short.entry + 2 * EXTRA);
    assert_eq!(long.saved, short.saved.map(|n| n + EXTRA));
    assert_eq!(long.parked, short.parked.map(|n| n + 4 * EXTRA));
    assert_eq!(long.awake, short.awake.map(|n| n + 3 * EXTRA));
    assert_eq!(long.done, short.done + EXTRA);
    assert_eq!(long.released, short.released);
}

#[test]
fn displaced_list_prevents_a_late_armed_effect_before_repark() {
    let baseline = run(false, false, false, HIGH).awake[0];
    // Round the short sample so a slot-sized change keeps the same L.
    // The log and active report fit. The displaced copy crosses L.
    let limit = baseline.next_multiple_of(4096) + 5 * EXTRA / 2;
    assert_eq!(run(false, false, false, limit).effect, "List[1, 1]");
    assert_eq!(run(true, false, false, limit + EXTRA).effect, "List[1, 1]");
    assert_eq!(run(true, false, false, limit).effect, "List[blocked, 0]");
}

#[test]
fn get_displaces_stamped_errors_or_their_spare_slots_on_both_wakes() {
    // In the form itself, leaving the segment truncates the handled tail.
    // Outside Get, the enclosing Check retains the entry as well as its slots.
    let check = r#"Check[ThrowException["GuestError"],0];"#;
    let body = concat!(
        r#"InputString["one"];first=ReadDisplaced[];"#,
        r#"InputString["two"];{first,ReadDisplaced[]}"#,
    );
    for outside in [false, true] {
        let (outer, inner) = if outside { (check, "") } else { ("", check) };
        let script = format!("{inner}{body}");
        let source = format!(r#"{outer}Get["Errors`"]"#);
        let mut s = session(&[("Errors.rum", &script)]);
        s.exception_types.insert("GuestError".into(), None);
        s.register_builtin(BuiltinSpec::ordinary(
            "ThrowException",
            "Raise a registered error.",
            |s, head, args| s.eval_throw_exception(head, args),
            MemoryGrowthContract::NonAmplifying,
        ));
        s.register_builtin(BuiltinSpec::ordinary(
            "ReadDisplaced",
            "Read the enclosing bytes on an unarmed wake.",
            |s, _, _| {
                assert!(s.current_memory_limit.is_none());
                assert!(s.last_message_list.is_empty());
                assert_eq!(s.handled_non_loader_eval_errors.len(), 1);
                Ok(Expr::integer(BigInt::from(s.engine.active_bytes())))
            },
            MemoryGrowthContract::NonAmplifying,
        ));
        let mut expected = Vec::new();
        for prompt in ["one", "two"] {
            let result = if prompt == "one" {
                s.eval_request(&source)
            } else {
                s.resume_eval_request_with_input("ok")
            };
            suspended(result, prompt);
            assert_eq!(s.last_message_list.len(), 1);
            assert_eq!(s.last_message_list[0].tag, "nocatch");
            assert_eq!(s.handled_non_loader_eval_errors.len(), usize::from(outside));
            let saved = s.pending_suspension.as_ref().unwrap();
            assert_eq!(
                saved.occurrence_bytes(),
                Bytes::Exact(s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension))
            );
            let messages = s.walked_memory_owner_bytes(MemoryOwner::LastMessageList);
            let handled = s.walked_memory_owner_bytes(MemoryOwner::HandledNonLoaderEvalErrors);
            assert!(handled > 0);
            assert_eq!(s.engine.active_bytes(), 0);
            eprintln!("outside={outside} {prompt} messages={messages} handled={handled}");
            expected.push(Expr::integer(BigInt::from(messages + handled)));
        }
        let result = s.resume_eval_request_with_input("ok").unwrap();
        assert_eq!(result.value, Expr::call(system_expr("List"), expected));
        assert_eq!(result.messages.len(), 1);
        assert!(s.handled_non_loader_eval_errors.is_empty());
        assert_eq!(s.engine.active_bytes(), 0);
        idle(&mut s);
    }
}

#[test]
fn get_releases_displaced_storage_on_cancellation_and_reply_panic() {
    struct BadReply;
    impl From<BadReply> for String {
        fn from(_: BadReply) -> Self {
            panic!("guest input conversion")
        }
    }
    for cancel in [true, false] {
        let mut s = session(&[(
            "Rollback.rum",
            "Message[Global`g::t]\nGlobal`marker=1;InputString[\"one\"];InputString[\"two\"];77",
        )]);
        s.eval_request(r#"Global`g::t="emitted""#).unwrap();
        let handle = s.request_cancel_handle();
        suspended(
            s.eval_request(r#"MemoryConstrained[Get["Rollback`"],100000000]"#),
            "one",
        );
        suspended(s.resume_eval_request_with_input("ok"), "two");
        assert_eq!(s.last_message_list[0].text, "emitted");
        if cancel {
            handle.cancel();
            let done = s.resume_eval_request_with_input("unused").unwrap();
            assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
            idle(&mut s);
        } else {
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                s.resume_eval_request_with_input(BadReply)
            }))
            .unwrap_err();
            assert_eq!(
                panic.downcast_ref::<&str>(),
                Some(&"guest input conversion")
            );
        }
        assert_eq!(s.engine.active_bytes(), 0);
        assert_eq!(s.retained_admission_bytes(), Some(0));
        assert_eq!(RESTORES.with(Cell::get), 1);
        assert_eq!(
            CLOSES.with(|events| events.borrow().clone()),
            [("Rollback.rum".into(), 0, true, "0".into())]
        );
    }
}
