//! Finite Rust productions for the saved entry and both owners of the
//! cursor. Tokens here are test patterns. Matching a subexpression is
//! insufficient: final position, locals, arity, arms and exits all matter.
use super::{OPERATIONS, source::Unit};
use quote::{format_ident, quote};

pub(super) const FILE: &str = "S/functional_ops/feedback/prepared.rs";

pub(super) fn entry(u: &Unit) -> Result<(), String> {
    for &(operation, handler) in &OPERATIONS[1..] {
        let entry = format_ident!("{handler}");
        let params = quote!(s: &mut Session, head: &Expr, args: &SharedArgs);
        // The trailing comma on multiline signatures is a token.
        let comma = (handler != "fold" && handler != "nest").then(|| quote!(,));
        u.driver(
            handler,
            quote! {
                pub(crate) fn #entry(#params #comma) -> Result<Expr, EvalError> {
                    invoke(s, #operation, head, args)
                }
            },
            "Tail saved registration",
        )?;
    }
    // The two ? operands and Prepared::next are separate roots of the
    // synchronous closure. The Fold cursor is consumed on this arm: the
    // approved saved route (FoldList alone) hands the cursor to the
    // runtime-owned retained-cursor scope; every other prepared operation
    // keeps the plain drive and the VM cursor's behavior.
    let start = quote! {
        if is_iteration(name) {
            iteration::start(s, name, args)?
        } else {
            folds::start(s, name, args, fallback)?
        }
    };
    u.driver(
        "invoke",
        quote! {
            fn invoke(
                s: &mut Session, operation: &str, head: &Expr, args: &SharedArgs,
            ) -> Result<Expr, EvalError> {
                let name = Symbol::system(operation);
                let fallback = matches!(
                    operation, "FoldPair" | "FoldWhile" | "SequenceFold" | "SequenceFoldList"
                ).then_some(head);
                let initial = #start;
                match initial {
                    Start::Done(value) => Ok(value),
                    Start::Run(Cursor::Fold(fold)) => {
                        let prepared = Prepared {
                            name, args: args.clone(), fallback: fallback.cloned(), fold,
                        };
                        if operation == "FoldList" {
                            s.with_retained_cursor(Arc::new(prepared), Prepared::drive_saved_fold_list)
                        } else {
                            prepared.drive(s)
                        }
                    }
                    Start::Run(_) => Err(unsupported("expected a fold or iteration cursor")),
                }
            }
        },
        "Tail saved enclosure",
    )
}

pub(super) fn drive(u: &Unit) -> Result<(), String> {
    u.driver(
        "Prepared",
        quote! {
            struct Prepared {
                name: Symbol, fallback: Option<Expr>, args: SharedArgs, fold: Fold,
            }
        },
        "cursor payload",
    )?;
    // The cursor is an Arc held in a Rust local across each synchronous guest
    // call; its roots are lent to the session for that call, and uniqueness is
    // re-established per step so a clone-on-advance cannot hide a broken lend.
    let lend = quote! {
        let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));
        let witness = rum_runtime::kernel_api::slot_witness(&produced);
        match produced {
            Ok(value) => answer = Some(value),
            Err(EvalError::InputRequired { request }) => {
                return witness.suspend(s, request, FeedbackAnswer::new(cursor));
            }
            Err(error) => return Err(error),
        }
    };
    u.driver(
        "Prepared::drive",
        quote! {
            fn drive(self, s: &mut Session) -> Result<Expr, EvalError> {
                let mut cursor = Arc::new(self);
                let mut answer = None;
                loop {
                    let step = match Arc::get_mut(&mut cursor) {
                        Some(live) => live.next(s, answer.take(), EditRoute::Vm)?,
                        None => return Err(unsupported("feedback cursor is still lent")),
                    };
                    match step {
                        Step::Continue => (),
                        Step::Return(value) => return Ok(value),
                        Step::Evaluate(expr) => { #lend }
                    }
                }
            }
        },
        "Continue produced Expr",
    )?;
    // The approved saved route is a second driver with the same lending
    // discipline: every step edit runs through the entry's turn, and a real
    // wait first freezes the runtime-owned entry (a refusal retires the
    // recorded child) and only then parks the state in the frame.
    let saved_lend = quote! {
        let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));
        let witness = rum_runtime::kernel_api::slot_witness(&produced);
        match produced {
            Ok(value) => answer = Some(value),
            Err(EvalError::InputRequired { request }) => {
                s.freeze_retained_cursor::<Prepared, FeedbackAnswer>(turn, &cursor)?;
                return witness.suspend(s, request, FeedbackAnswer::new(cursor));
            }
            Err(error) => return Err(error),
        }
    };
    u.driver(
        "Prepared::drive_saved_fold_list",
        quote! {
            fn drive_saved_fold_list(
                s: &mut Session, turn: &RetainedCursorTurn, mut cursor: Arc<Prepared>,
            ) -> Result<Expr, EvalError> {
                let mut answer = None;
                loop {
                    let step = match Arc::get_mut(&mut cursor) {
                        Some(live) => live.next(s, answer.take(), EditRoute::Saved(turn))?,
                        None => return Err(unsupported("feedback cursor is still lent")),
                    };
                    match step {
                        Step::Continue => (),
                        Step::Return(value) => return Ok(value),
                        Step::Evaluate(expr) => { #saved_lend }
                    }
                }
            }
        },
        "Continue saved produced Expr",
    )
}

pub(super) fn receiver(u: &Unit) -> Result<(), String> {
    u.driver(
        "FeedbackAnswer",
        quote! {
            #[derive(FrameRootTrace, rum_runtime::kernel_api::PureFrameAbandon)]
            struct FeedbackAnswer {
                state: Mutex<Option<Arc<Prepared>>>,
            }
        },
        "feedback payload",
    )?;
    u.driver(
        "FeedbackAnswer::new",
        quote! {
            fn new(state: Arc<Prepared>) -> Self {
                Self { state: Mutex::new(Some(state)), }
            }
        },
        "fresh receiver",
    )?;
    let header = quote! {
        impl TypedFrame for FeedbackAnswer {
            type Input = Expr;
            type Output = Expr;
        }
    };
    if u.named("FeedbackAnswer::resume")?.header != header.to_string() {
        return Err("feedback Expr -> Expr slot".into());
    }
    let take = quote! {
        let Some(mut state) = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take()
        else {
            return TypedAction::complete(Err(unsupported("feedback answer already consumed")));
        };
    };
    // Only a saved FoldList re-admits the taken state. The fresh turn
    // governs each step and must be consumed before the action installs
    // the successor. The other eleven handlers retain their plain route.
    u.driver(
        "FeedbackAnswer::resume",
        quote! {
            fn resume<'r>(
                self: Arc<Self>, s: &mut Session, result: Result<Expr, EvalError>,
                _: ContinueToken<'r, Self>,
            ) -> TypedAction<Expr> {
                let answer = match result {
                    Ok(value) => value,
                    Err(error) => return TypedAction::complete(Err(error)),
                };
                #take
                let turn = if state.name.name() == "FoldList" {
                    match s.reestablish_retained_cursor(&state) {
                        Ok(turn) => Some(turn),
                        Err(error) => return TypedAction::complete(Err(error)),
                    }
                } else {
                    None
                };
                let mut answer = Some(answer);
                loop {
                    let route = match turn.as_ref() {
                        Some(turn) => EditRoute::Saved(turn),
                        None => EditRoute::Vm,
                    };
                    let step = match Arc::get_mut(&mut state) {
                        Some(live) => live.next(s, answer.take(), route),
                        None => {
                            return TypedAction::complete(Err(unsupported(
                                "feedback answer state is still lent",
                            )));
                        }
                    };
                    match step {
                        Ok(Step::Continue) => (),
                        Ok(Step::Return(value)) => return TypedAction::complete(Ok(value)),
                        Ok(Step::Evaluate(expr)) => {
                            let successor = match turn.as_ref() {
                                Some(turn) => {
                                    match s.transfer_retained_cursor(turn, state, FeedbackAnswer::new) {
                                        Ok(successor) => successor,
                                        Err(error) => return TypedAction::complete(Err(error)),
                                    }
                                }
                                None => FeedbackAnswer::new(state),
                            };
                            return TypedAction::evaluate(expr, successor);
                        }
                        Err(error) => return TypedAction::complete(Err(error)),
                    }
                }
            }
        },
        "Continue fresh feedback successor",
    )
}
