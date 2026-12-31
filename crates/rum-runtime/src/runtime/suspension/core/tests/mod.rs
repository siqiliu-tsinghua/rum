//! Live VM boundary fixtures for retained cursor ownership.
use super::*;
use crate::runtime::accounting_mode::RetainedCursorTurn;
use crate::runtime::debug_tools::resources::{MemoryOwner, vm_payload_bytes};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Weak};

mod retained_cursor;

const HIGH: usize = 1_000_000_000;

struct Payload {
    value: Expr,
    walks: AtomicUsize,
}

impl Payload {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            value: Expr::string("x".repeat(4096)),
            walks: AtomicUsize::new(0),
        })
    }

    fn bytes(&self) -> usize {
        vm_payload_bytes(|v| self.value.trace_roots(v))
    }

    fn walks(&self) -> usize {
        self.walks.load(Ordering::Relaxed)
    }
}

impl FrameRootTrace for Payload {
    fn trace_roots(&self, v: &mut dyn FrameRootVisitor) {
        self.walks.fetch_add(1, Ordering::Relaxed);
        self.value.trace_roots(v);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, rum_derive::FrameRootTrace)]
enum Exit {
    Return,
    Error,
    Cancel,
    Panic,
    WakeShort,
    TransferShort,
    Successor,
}

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct CursorReceiver {
    state: Mutex<Option<Arc<Payload>>>,
    exit: Exit,
}

fn shell() -> usize {
    // The two Arc headers, the adapter's pointer and the concrete receiver.
    5 * size_of::<usize>() + size_of::<CursorReceiver>()
}

fn total(s: &Session) -> usize {
    s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap()
}

fn empty_ledger(s: &Session) -> bool {
    let snapshot = s.retention_snapshot().unwrap();
    snapshot.live == 0 && snapshot.bytes == Some(0)
}

fn check_exit(s: &Session) -> Result<(), &'static str> {
    s.retained_cursor_discipline()?;
    if s.retained_cursor_live_entries() != (0, 0) {
        return Err("unconsumed wake entry");
    }
    if !empty_ledger(s) {
        return Err("unreleased lease");
    }
    Ok(())
}

/// The driver retains the (now empty) receiver at the front through resume.
/// There must be zero further receivers until the action is executed.
fn only_receiver(s: &Session, bytes: usize) {
    assert!(s.pending_suspension.is_none());
    let queue = &s.resuming_suspension.as_ref().unwrap().frames;
    let mut cells = Vec::new();
    queue.visit(|entry| {
        assert!(matches!(entry, EntryRef::Typed(_)));
        cells.push((
            entry.allocation_bytes(),
            vm_payload_bytes(|v| entry.trace_roots(v)),
        ));
    });
    assert_eq!(cells, [(shell(), bytes)]);
}

impl CursorReceiver {
    fn new(state: Arc<Payload>, exit: Exit) -> Self {
        Self {
            state: Mutex::new(Some(state)),
            exit,
        }
    }

    fn take(&self, s: &mut Session) -> Result<(RetainedCursorTurn, Arc<Payload>), EvalError> {
        let parked = total(s);
        let state = self.state.lock().unwrap().take().unwrap();
        let bytes = state.bytes();
        only_receiver(s, 0);
        // Measure both sides of the stale-high interval without running a
        // checkpoint (which validates the maintained total in test builds).
        let empty = s.current_memory_proxy_bytes_for_test();
        assert_eq!(parked, empty + bytes);
        assert_eq!(
            s.accounting_route.as_ref().unwrap().total_bytes,
            Some(parked)
        );
        let short = self.exit == Exit::WakeShort;
        let limit = parked - usize::from(short);
        s.current_memory_limit = Some(limit);
        let walks = state.walks();
        let ledger = s.retention_snapshot().unwrap();
        let result = s.reestablish_retained_cursor(&state);
        assert_eq!(state.walks(), walks + 1, "one re-establishment walk");
        assert_eq!(s.checkpoint_memory_proxy_bytes(), Some(empty));
        if short {
            assert!(
                matches!(result, Err(EvalError::MemoryConstraintExceeded { limit: n }) if n == limit)
            );
            assert_eq!(s.retention_snapshot(), Some(ledger));
            assert_eq!(check_exit(s), Ok(()));
        } else {
            assert!(result.is_ok());
            assert_eq!(total(s), parked);
            assert_eq!(s.retained_cursor_live_entries(), (0, 1));
            assert_eq!(s.retained_cursor_discipline(), Ok(()));
            let snapshot = s.retention_snapshot().unwrap();
            assert_eq!(snapshot.live, 1);
            assert_eq!(snapshot.bytes, Some(bytes));
            s.refresh_memory_owner(MemoryOwner::ResumingSuspension);
            assert_eq!(total(s), parked, "second refresh is idempotent");
        }
        s.current_memory_limit = Some(HIGH);
        result.map(|turn| (turn, state))
    }

    fn successor(
        &self,
        s: &mut Session,
        turn: &RetainedCursorTurn,
        state: Arc<Payload>,
    ) -> TypedAction<Expr> {
        let short = self.exit == Exit::TransferShort;
        let limit = total(s) + shell() - usize::from(short);
        s.current_memory_limit = Some(limit);
        let bytes = state.bytes();
        let walks = state.walks();
        let ledger = s.retention_snapshot().unwrap();
        let result = s.transfer_retained_cursor(turn, state, |state| {
            assert!(!short, "refusal cannot build a successor");
            assert_eq!(state.walks(), walks + 1, "one verification walk");
            Self::new(state, Exit::Return)
        });
        s.current_memory_limit = Some(HIGH);
        only_receiver(s, 0);
        if short {
            let Err(error) = result else {
                panic!("one byte short must refuse the successor");
            };
            assert!(
                matches!(error, EvalError::MemoryConstraintExceeded { limit: n } if n == limit)
            );
            assert_eq!(s.retained_cursor_live_entries(), (0, 1));
            assert_eq!(s.retention_snapshot(), Some(ledger));
            assert_eq!(s.retained_cursor_discipline(), Ok(()));
            return TypedAction::complete(Err(error));
        }
        let frame = result.unwrap();
        assert_eq!(vm_payload_bytes(|v| frame.trace_roots(v)), bytes);
        assert_eq!(check_exit(s), Ok(()));
        assert_eq!(
            s.retention_snapshot().unwrap().releases,
            ledger.releases + 1
        );
        assert!(
            s.transfer_retained_cursor(turn, Payload::new(), |p| Self::new(p, Exit::Error))
                .is_err()
        );
        let child = s.lower_text("ObserveCursorInstall[]").unwrap();
        TypedAction::evaluate(child, frame)
    }
}

impl TypedFrame for CursorReceiver {
    type Input = Expr;
    type Output = Expr;

    fn resume<'r>(
        self: Arc<Self>,
        s: &mut Session,
        input: Result<Expr, EvalError>,
        _: ContinueToken<'r, Self>,
    ) -> TypedAction<Expr> {
        let answer = input.unwrap();
        let (turn, state) = match self.take(s) {
            Ok(owner) => owner,
            Err(error) => return TypedAction::complete(Err(error)),
        };
        match self.exit {
            Exit::Successor | Exit::TransferShort => self.successor(s, &turn, state),
            Exit::Return => TypedAction::complete(Ok(answer)),
            Exit::Error => TypedAction::complete(Err(EvalError::Abort)),
            Exit::Cancel => {
                s.request_cancel_handle().cancel();
                let interrupted = s.evaluate(Expr::small_integer(7));
                assert!(matches!(interrupted, Err(EvalError::Cancelled)));
                TypedAction::complete(interrupted)
            }
            Exit::Panic => panic!("inside cursor wake"),
            Exit::WakeShort => panic!("refusal after take did not fire"),
        }
    }
}

fn observe_install(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    // Real guest entry, after consume_receiver and push_front_typed.
    only_receiver(s, Payload::new().bytes());
    assert_eq!(check_exit(s), Ok(()));
    assert_eq!(
        s.checkpoint_memory_proxy_bytes(),
        Some(s.current_memory_proxy_bytes_for_test())
    );
    s.eval_input_string(&[Expr::string("second")])
}

fn armed(exit: Exit) -> Session {
    let mut s = Session::new();
    s.register_builtin(BuiltinSpec::ordinary(
        "ObserveCursorInstall",
        "Check successor install.",
        observe_install,
        MemoryGrowthContract::Delegated,
    ));
    if exit == Exit::Cancel {
        let ticket = s.accept_cancellable_request().unwrap();
        s.install_accepted_request(ticket).unwrap();
    }
    s.resource_limits.eval_memory_limit = Some(HIGH);
    s.begin_top_level_interrupt_budget();
    s
}

fn park(exit: Exit) -> (Session, Weak<Payload>) {
    let mut s = armed(exit);
    let state = Payload::new();
    let weak = Arc::downgrade(&state);
    let result = s.with_retained_cursor(state, |s, turn, state| {
        assert_eq!(state.walks(), 1, "one drive admission walk");
        let child = s.lower_text("InputString[\"first\"]").unwrap();
        let result = s.evaluate(child);
        let witness = slot_witness(&result);
        let Err(EvalError::InputRequired { request }) = result else {
            panic!("the first child must park");
        };
        let before = state.walks();
        s.freeze_retained_cursor::<_, CursorReceiver>(turn, &state)?;
        assert_eq!(state.walks(), before + 1, "one freeze verification walk");
        assert_eq!(check_exit(s), Ok(()));
        witness.suspend(s, request, CursorReceiver::new(state, exit))
    });
    assert!(matches!(result, Err(EvalError::InputRequired { .. })));
    assert_eq!(check_exit(&s), Ok(()));
    assert_eq!(s.retention_snapshot().unwrap().releases, 1);
    (s, weak)
}
