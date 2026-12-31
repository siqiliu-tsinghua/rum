use super::*;
use crate::runtime::debug_tools::resources::occurrence::expression;
use crate::runtime::options::{OptionReentry, OptionReentryDeclaration};
use crate::runtime::suspension::trace::{FrameRootTrace, FrameRootVisitor};

fn session(armed: bool) -> Session {
    let mut session = Session::new();
    session.install_option_reentry_domain(DOMAIN);
    if armed {
        session.current_memory_limit = Some(1_000_000_000);
        session.note_accounting_arm();
    }
    session
}

fn defaults(session: &mut Session) -> Symbol {
    let symbol = Symbol::system("OptionOwner544");
    let rules = Expr::call(
        system_expr("List"),
        vec![Expr::call(
            system_expr("Rule"),
            vec![
                system_expr("Payload544"),
                Expr::string("default".repeat(10_000)),
            ],
        )],
    );
    let options = session
        .compile_assigned_options_from_resolved(&rules)
        .unwrap();
    session.set_options_for_symbol(symbol.clone(), options);
    symbol
}

fn released(session: &Session) {
    assert!(
        session
            .accounting_route
            .as_ref()
            .unwrap()
            .prefixes
            .is_empty()
    );
    if let Some(snapshot) = session.retention_snapshot() {
        assert_eq!(snapshot.bytes, Some(0));
        assert_eq!(snapshot.live, 0);
    }
}

#[test]
fn option_owner_snapshot_charges_defaults_and_copies() {
    let mut session = session(true);
    let symbol = defaults(&mut session);
    let state = snapshot::<AccountingShadow>(&mut session, &symbol, &[]).unwrap();
    assert_eq!(state.defaults, 1);
    let payload = expression(&state.values[0]).ceiling_bytes();
    let expected = payload
        + (state.values.capacity() - 1) * size_of::<Expr>()
        + size_of::<Vec<Expr>>()
        + 2 * size_of::<usize>();
    assert_eq!(
        session.retention_snapshot().unwrap().bytes,
        Some(expected),
        "snapshot charge must include the copied default occurrence"
    );
    state.guest(&mut session, |session| {
        let base = session.current_memory_proxy_bytes_for_test();
        session.current_memory_limit = Some(base + 1000);
        assert!(
            matches!(
                session.enforce_active_memory_limit_for_projected_bytes(0),
                Err(EvalError::MemoryConstraintExceeded { .. })
            ),
            "default snapshot must remain charged at the guest checkpoint"
        );
    });
    drop(state);
    released(&session);
}

#[test]
fn option_owner_capacity_and_callback_adoption() {
    let mut session = session(true);
    let mut state =
        snapshot::<AccountingShadow>(&mut session, &Symbol::system("NoDefaults544"), &[]).unwrap();
    let base = session.current_memory_proxy_bytes_for_test();
    session.current_memory_limit = Some(base + SHARED_BYTES + 1000);
    assert!(matches!(
        state.adopt(&mut session, Expr::string("incoming".repeat(10_000))),
        Err(EvalError::MemoryConstraintExceeded { .. })
    ));
    assert_eq!(
        state.values.capacity(),
        0,
        "callback must acquire its charge before reserve"
    );
    session.current_memory_limit = Some(1_000_000_000);
    for _ in 0..5 {
        state.adopt(&mut session, Expr::small_integer(4)).unwrap();
        let expected = state
            .values
            .iter()
            .map(|v| expression(v).ceiling_bytes())
            .sum::<usize>()
            + (state.values.capacity() - state.values.len()) * size_of::<Expr>()
            + SHARED_BYTES;
        assert_eq!(
            session.retention_snapshot().unwrap().bytes,
            Some(expected),
            "prefix and actual spare capacity must both be charged"
        );
    }
    assert!(state.values.capacity() > state.values.len());
    drop(state);
    released(&session);
}

#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
struct CheckHandoff;
const DOMAIN: &[OptionReentryDeclaration] = &[OptionReentryDeclaration::of::<CheckHandoff>(
    "test::CheckHandoff544",
)];

impl OptionReentry for CheckHandoff {
    fn symbol_name(self) -> &'static str {
        "OptionOwner544"
    }
    fn resume(
        self,
        session: &mut Session,
        _: &Expr,
        _: &[Expr],
        options: RetainedOptions<'_>,
    ) -> Result<Expr, EvalError> {
        assert_eq!(options.len(), 1);
        let before = session.current_memory_proxy_bytes_for_test();
        session.current_memory_limit = Some(before + 1000);
        session.note_accounting_arm();
        assert!(
            matches!(
                session.enforce_active_memory_limit_for_projected_bytes(0),
                Err(EvalError::MemoryConstraintExceeded { .. })
            ),
            "handoff owner must be visible when the consumer arms a limit"
        );
        Ok(system_expr("True"))
    }
}

#[test]
fn option_owner_handoff_and_late_arm_keep_original_visible() {
    for armed in [false, true] {
        let mut session = session(armed);
        defaults(&mut session);
        let result = session
            .merged_option_exprs_for_system_symbol(CheckHandoff, &system_expr("List"), &[], &[])
            .unwrap();
        assert_eq!(result, system_expr("True"));
        released(&session);
    }
}

#[test]
fn option_handoff_checks_domain_identity_when_generations_collide() {
    let mut source = session(false);
    let symbol = defaults(&mut source);
    let state = snapshot::<Unarmed>(&mut source, &symbol, &[]).unwrap();
    let mut destination = Session::new();
    destination.install_option_reentry_domain(&[]);
    destination.register_option_reentry::<CheckHandoff>();
    assert_eq!(
        source.option_domain_generation(),
        destination.option_domain_generation()
    );
    let result = drive(
        &mut destination,
        state,
        &symbol,
        &[],
        0,
        CheckHandoff,
        &system_expr("List"),
        &[],
    )
    .unwrap();
    assert_eq!(
        result,
        system_expr("$Failed"),
        "equal generations cannot authorize a different domain"
    );
    released(&source);
    released(&destination);
}

#[test]
fn option_owner_guest_error_and_unwind_release() {
    for armed in [false, true] {
        let mut session = session(armed);
        let symbol = defaults(&mut session);
        let run = |session: &mut Session| {
            if armed {
                let state = snapshot::<AccountingShadow>(session, &symbol, &[]).unwrap();
                state.guest(session, |_| panic!("option owner unwind544"));
            } else {
                let state = snapshot::<Unarmed>(session, &symbol, &[]).unwrap();
                state.guest(session, |_| panic!("option owner unwind544"));
            }
        };
        assert!(catch_unwind(AssertUnwindSafe(|| run(&mut session))).is_err());
        released(&session);
        let state = snapshot::<Unarmed>(&mut session, &symbol, &[]).unwrap();
        let error = state.guest(&mut session, |_| {
            Err::<(), _>(EvalError::Return {
                value: Expr::string("error544"),
            })
        });
        assert!(
            matches!(error, Err(EvalError::Return { value }) if value == Expr::string("error544"))
        );
        drop(state);
        released(&session);
    }
}

#[test]
fn option_flat_late_arm_accounts_slots_and_preflights_freeze() {
    let mut session = session(false);
    let explicit = vec![Expr::small_integer(1); 6];
    let mut state =
        snapshot::<Unarmed>(&mut session, &Symbol::system("NoDefaults545"), &explicit).unwrap();
    for _ in 0..5 {
        state.adopt(&mut session, Expr::small_integer(7)).unwrap();
    }
    assert!(session.retention_snapshot().is_none());
    let expected = state
        .values
        .iter()
        .map(|v| expression(v).ceiling_bytes())
        .sum::<usize>()
        + (state.values.capacity() - state.values.len()) * size_of::<Expr>()
        + 2 * size_of::<usize>();
    state.guest(&mut session, |session| {
        session.current_memory_limit = Some(1_000_000_000);
        session.note_accounting_arm();
        assert_eq!(session.retained_admission_bytes(), Some(expected));
    });
    let state = state.arm(&mut session).unwrap();
    assert_eq!(session.retention_snapshot().unwrap().bytes, Some(expected));
    let base = session.current_memory_proxy_bytes_for_test();
    session.current_memory_limit = Some(base + expected);
    assert!(
        matches!(
            state.values.into_vec(&mut session),
            Err(EvalError::MemoryConstraintExceeded { .. })
        ),
        "flat freeze must admit its destination slots before allocating"
    );
    drop(state.receipt);
    released(&session);
}

#[test]
fn pending_terminal_read_owns_the_call_and_unissued_rules() {
    use crate::runtime::vm::reconstruct::library::Next;
    #[derive(Default)]
    struct Roots(Vec<Expr>, Vec<(usize, usize)>);
    impl FrameRootVisitor for Roots {
        fn visit_expr(&mut self, e: &Expr) {
            self.0.push(e.clone());
        }
        fn visit_symbol(&mut self, _: &Symbol) {}
        fn visit_vm_capacity(&mut self, n: usize, w: usize) {
            self.1.push((n, w));
        }
    }
    let mut s = Session::new_suspension_vm();
    let args = [Expr::string("argument")];
    let head = system_expr(CheckHandoff.symbol_name());
    let rules = [
        s.lower_text("early -> 11").unwrap(),
        s.lower_text("ask :> first").unwrap(),
        s.lower_text("late :> unissued").unwrap(),
    ];
    // Inspect the frame before a handoff, without a registered consumer
    // or caller roots which could conceal a missing occurrence.
    let step = s.vm_option_step(Symbol::system(CheckHandoff.symbol_name()), None, |s| {
        s.vm_terminal_options(CheckHandoff, &head, &args, &rules)
    });
    let Ok(Next::Call(body, cursor)) = step else {
        panic!("missing option callback")
    };
    assert_eq!(body, Expr::symbol("first"));
    let mut live = Roots::default();
    cursor.trace_roots(&mut live);
    cursor.visit_capacity(&mut live);
    assert_eq!(live.0, [vec![head], args.to_vec(), rules.to_vec()].concat());
    let header = 2 * size_of::<usize>() + size_of::<Vec<Expr>>();
    assert!(
        matches!(live.1.as_slice(), [(slots, width), (1, h), (0, spare)]
            if *slots>=3 && *width==size_of::<Expr>() && *h == header && *spare == size_of::<Expr>()),
        "rule storage and independently owned terminal arguments: {:?}",
        live.1
    );
    assert!(matches!(cursor.advance(&mut s,Some(system_expr("True"))),
        Ok(Next::Done(value)) if value==system_expr("$Failed")));
}

fn option_prefix_sweep<M: Mode>(armed: bool) {
    let mut session = crate::runtime::test_builtins::session_with_test_control_builtins();
    session.install_option_reentry_domain(DOMAIN);
    if armed {
        session.current_memory_limit = Some(1_000_000_000);
        session.note_accounting_arm();
    }
    let before = session.gc_candidate_gensyms.clone();
    let outcome = session
        .eval_text("Module[{gcOptionReply}, gcOptionReply = 711; Hold[gcOptionReply]]")
        .unwrap();
    let candidate = *session
        .gc_candidate_gensyms
        .iter()
        .find(|candidate| !before.contains(*candidate))
        .unwrap();
    assert!(session.definitions.contains_key(&candidate));
    let hold = outcome.value.clone();
    drop(outcome);
    // One explicit rule gives the unarmed flat buffer its reply slot, the
    // same slot a delayed option reply adopts into during a real drive.
    let symbol = Symbol::system("NoDefaults544");
    let explicit = [Expr::call(
        system_expr("Rule"),
        vec![Expr::string("Probe544"), Expr::string("explicit")],
    )];
    let mut state = snapshot::<M>(&mut session, &symbol, &explicit).unwrap();
    state.adopt(&mut session, hold).unwrap();
    // The delayed-reply guest call keeps the resolved prefix installed;
    // a sweep there must see the earlier reply's expressions.
    state.guest(&mut session, |session| {
        session.collect_and_sweep_dead_gensyms(&[]);
    });
    assert!(
        session.definitions.contains_key(&candidate),
        "the option prefix must root an earlier reply"
    );
    drop(state);
    session.collect_and_sweep_dead_gensyms(&[]);
    assert!(
        !session.definitions.contains_key(&candidate),
        "a released reply must be collected"
    );
}

#[test]
fn option_prefix_expressions_remain_gc_roots_during_a_later_reply_sweep() {
    option_prefix_sweep::<Unarmed>(false);
    option_prefix_sweep::<AccountingShadow>(true);
}

#[test]
fn bridge_prefix_expressions_remain_gc_roots_during_the_guest_crossing() {
    use crate::runtime::test_builtins::session_with_test_control_builtins;
    let mut session = session_with_test_control_builtins();
    let before = session.gc_candidate_gensyms.clone();
    let outcome = session
        .eval_text("Module[{gcBridgeReply}, gcBridgeReply = 711; Hold[gcBridgeReply]]")
        .unwrap();
    let candidate = *session
        .gc_candidate_gensyms
        .iter()
        .find(|candidate| !before.contains(*candidate))
        .unwrap();
    let hold = outcome.value.clone();
    drop(outcome);
    // Force the next Module finish to sweep while the bridge owns the prefix.
    session.gensym_gc_watermark = session.gc_candidate_gensyms.len();
    let trigger = session
        .lower_text("Module[{gcBridgeTrigger}, gcBridgeTrigger = 1; 0]")
        .unwrap();
    session
        .with_unarmed_retention(|mut cx, mut values| {
            cx.push(&mut values, hold.clone())?;
            let callback = match cx.evaluate(values, trigger.clone()) {
                Ok(callback) => callback,
                Err(failure) => return Ok(failure.finish()),
            };
            let (cx, values) = match callback.adopt() {
                Ok(adopted) => adopted,
                Err(failure) => return Ok(failure.finish()),
            };
            cx.finish_list(values)
        })
        .unwrap();
    assert!(
        session.definitions.contains_key(&candidate),
        "the bridge prefix must root its owned occurrences"
    );
    session.collect_and_sweep_dead_gensyms(&[]);
    assert!(
        !session.definitions.contains_key(&candidate),
        "a released bridge occurrence must be collected"
    );
}
