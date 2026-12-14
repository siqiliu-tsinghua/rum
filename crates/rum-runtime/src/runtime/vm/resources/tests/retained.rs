use super::*;

#[test]
fn repeated_reply_occurrences_follow_the_live_parked_limit() {
    const EXTRA: usize = 50_000;
    let mut controls = [0; 3];
    for long in [false, true] {
        let mut s = armed();
        let mut stop = s.eval_request(r#"{InputString["a"],InputString["b"],InputString["c"]}"#);
        let answer = "v".repeat(1 + usize::from(long) * EXTRA);
        for (i, prompt) in ["a", "b", "c"].iter().enumerate() {
            assert_eq!(
                stop.unwrap_err().error,
                SessionRequestError::InputRequired {
                    request: RuntimeInputRequest::new(*prompt)
                }
            );
            let walked = session_breakdown(&s);
            let pending = walked.field("pending_suspension").ceiling_bytes();
            if !long {
                controls[i] = pending;
            }
            let delta = pending - controls[i];
            assert_eq!(delta, usize::from(long) * i * EXTRA);
            let total = walked.total().ceiling_bytes();
            assert_eq!(Some(total), s.checkpoint_memory_proxy_bytes());
            assert_eq!(s.retained_admission_bytes(), Some(0));
            s.current_memory_limit = Some(total);
            s.enforce_active_memory_limit_for_projected_bytes(0)
                .unwrap();
            s.current_memory_limit = Some(total - 1);
            assert!(
                matches!(s.enforce_active_memory_limit_for_projected_bytes(0),
                Err(EvalError::MemoryConstraintExceeded{limit}) if limit==total-1)
            );
            println!(
                "parked occurrences={i} delta={delta} admitted={total} refused={}",
                total - 1
            );
            s.current_memory_limit = Some(usize::MAX);
            stop = s.resume_eval_request_with_input(answer.clone());
        }
        let Expr::Call { args, .. } = stop.unwrap().value else {
            panic!("expected list")
        };
        assert_eq!(
            args.as_slice(),
            [
                Expr::string(answer.clone()),
                Expr::string(answer.clone()),
                Expr::string(answer)
            ]
        );
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
            0
        );
        s.assert_maintained_memory_accounting();
    }
}

#[test]
fn a_rollback_snapshot_charges_its_own_queued_response() {
    let mut before = 0;
    for len in [1, 10_001] {
        let mut s = armed();
        let text = "x".repeat(len);
        s.queue_input_response(text.clone());
        let trial = Rc::new(Cell::new(None));
        let record = trial.clone();
        with_turn_observer(Box::new(move|m,_|{
            if record.get().is_none() && m.frames.iter().any(|f|
                matches!(f,Frame::Scope(scope) if matches!(scope.phase,crate::runtime::vm::scope::Phase::Trial(..)))
            ) {
                record.set(Some(m.payload_bytes()));
            }
            Ok(())
        }),||s.eval_request("ValueQ[InputString[]]")).unwrap();
        let active = trial.get().unwrap();
        if len == 1 {
            before = active;
        }
        assert_eq!(active - before, len - 1);
        s.assert_maintained_memory_accounting();
        assert_eq!(
            s.eval_request("InputString[]").unwrap().value,
            Expr::string(text)
        );
        assert_eq!(s.engine.active_bytes(), 0);
        println!(
            "trial snapshot active={active} queue delta={}",
            active - before
        );
    }
}

#[test]
fn reduced_ceiling_on_wake_refuses_a_live_parked_machine_before_reading() {
    struct Reply(Rc<Cell<bool>>);
    impl From<Reply> for String {
        fn from(r: Reply) -> Self {
            r.0.set(true);
            "delivered".into()
        }
    }
    for refuse in [false, true] {
        let mut s = armed();
        s.eval_request(READ).unwrap_err();
        s.resume_eval_request_with_input("x".repeat(100_000))
            .unwrap_err();
        assert_eq!(s.pending_input_request().unwrap().prompt, "again");
        let pending = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
        assert!(pending > 100_000);
        if refuse {
            s.current_memory_limit = Some(90_000);
        }
        let read = Rc::new(Cell::new(false));
        let outcome = s
            .resume_eval_request_with_input(Reply(read.clone()))
            .unwrap();
        assert_eq!(read.get(), !refuse);
        assert_eq!(
            outcome.termination,
            refuse.then_some(EvalTerminationReason::MemoryLimit)
        );
        if !refuse {
            let Expr::Call { args, .. } = outcome.value else {
                panic!("expected list")
            };
            assert_eq!(args.last(), Some(&Expr::string("delivered")));
        }
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::ResumingSuspension),
            0
        );
        s.assert_maintained_memory_accounting();
        println!("parked={pending} refuse={refuse} reply read={}", read.get());
    }
}
