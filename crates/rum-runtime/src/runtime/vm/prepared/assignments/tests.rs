use super::*;
use crate::runtime::{
    SessionRequestError, debug_tools::resources::MemoryOwner, profiling::tests::engine_support,
};

#[test]
fn extra_answers_are_rejected_before_publishing_a_definition_or_selection() {
    let mut s = Session::new_suspension_vm();
    s.eval_request("data={7}").unwrap();
    let before = s.snapshot_definitions_source().unwrap();
    let set = Symbol::system("Set");
    let data = *expr_as_symbol(&Expr::symbol("data")).unwrap();
    let delayed = Symbol::system("SetDelayed");
    let rhs = Expr::small_integer(99);
    let selector = Expr::small_integer(1);
    for (work, answers) in [
        (
            Work::Commit(delayed, SharedArgs::default(), None),
            vec![rhs.clone(), s.lower_text("f[x__]").unwrap()],
        ),
        (
            Work::SetPart(
                data,
                vec![selector.clone()].into(),
                Selection::Part(None),
                rhs.clone(),
            ),
            vec![selector],
        ),
        (
            Work::StoreAssociation(
                Symbol::system("AssociateTo"),
                SharedArgs::default(),
                Box::new(s.vm_prepared_definition(Expr::symbol("data"))),
            ),
            vec![rhs],
        ),
    ] {
        let mut parent = Prepared::new(&s, set, SharedArgs::default(), 1);
        let mut values = vec![Expr::string("caller"), Expr::string("extra")];
        values.extend(answers);
        let original = values.clone();
        assert!(
            matches!(parent.finish(&mut s,&mut values,work),Err(EvalError::VmError(msg)) if msg=="invalid prepared assignment result slots")
        );
        assert_eq!(values, original);
        assert_eq!(s.snapshot_definitions_source().unwrap(), before);
    }
}

#[derive(Default)]
struct Saved {
    replies: usize,
    symbols: Vec<Symbol>,
}

impl FrameRootVisitor for Saved {
    fn visit_expr(&mut self, expr: &Expr) {
        self.replies += usize::from(*expr == Expr::string("reply-one"));
    }
    fn visit_symbol(&mut self, name: &Symbol) {
        self.symbols.push(*name);
    }
}

fn evaluations() -> (u64, u64, u64, u64) {
    let rows = Session::logical_profile_test_rows();
    let (_, r) = rows
        .iter()
        .find(|(key, _)| key.contains("evaluate.total"))
        .unwrap();
    (r[0], r[1], r[8], r[9])
}

#[test]
fn prepared_store_and_guard_park_one_child_and_retire_the_parent_once() {
    // Two unfinished evaluation ranges (parent and current child) at each
    // input. An Input reply, unlike InputString, has its own parsed evaluation.
    for (setup, source, first, second, answer, closed) in [
        (
            &[][..],
            "f[x__,InputString[],InputString[]]:=h[x]",
            "reply-one",
            "two",
            "Null",
            1,
        ),
        (
            &["data={1,2}"],
            "data[[Input[]]]=InputString[]",
            "reply-one",
            "2",
            r#""reply-one""#,
            1,
        ),
        (
            &[],
            "TagSet[t,f[0][t,InputString[]],InputString[]]",
            "reply-one",
            "two",
            r#""reply-one""#,
            2,
        ),
        (
            &[
                "Options[f]={k->0}",
                "f[x_,OptionsPattern[]]:=p[OptionValue[k],InputString[]] /; Input[]",
            ],
            "f[3,k->1]",
            "True",
            "two",
            r#"p[1,"two"]"#,
            2,
        ),
    ] {
        for drop_at_second in [false, true] {
            let mut s = Session::new_suspension_vm();
            s.resource_limits.eval_memory_limit = Some(usize::MAX);
            for init in setup {
                assert!(s.eval_request(init).unwrap().messages.is_empty());
            }
            let _enabled = engine_support::enabled();
            let wait = s.eval_request(source).unwrap_err();
            assert!(matches!(
                wait.error,
                SessionRequestError::InputRequired { .. }
            ));
            assert_eq!(s.pending_vm_return_slots(), 1);
            assert_eq!(evaluations(), (0, 0, 0, 2), "{source}");
            s.assert_maintained_memory_accounting();

            let wait = s.resume_eval_request_with_input(first).unwrap_err();
            assert!(matches!(
                wait.error,
                SessionRequestError::InputRequired { .. }
            ));
            assert_eq!(s.pending_vm_return_slots(), 1);
            assert_eq!(evaluations(), (closed, closed, 0, 2), "{source}");
            let mut roots = Saved::default();
            s.pending_suspension
                .as_ref()
                .unwrap()
                .trace_frame_roots(&mut roots);
            assert_eq!(roots.replies, usize::from(first == "reply-one"), "{source}");
            if source.starts_with("data") {
                assert!(
                    roots
                        .symbols
                        .contains(expr_as_symbol(&Expr::symbol("data")).unwrap())
                );
            }
            s.assert_maintained_memory_accounting();
            if drop_at_second {
                drop(s);
                assert_eq!(evaluations(), (closed + 2, closed, 2, 0), "{source}");
            } else {
                let done = s.resume_eval_request_with_input(second).unwrap();
                assert_eq!(done.value, s.lower_text(answer).unwrap());
                assert!(done.messages.is_empty(), "{source}: {:?}", done.messages);
                let total = closed + 2 + u64::from(second == "2");
                assert_eq!(evaluations(), (total, total, 0, 0), "{source}");
                assert!(s.option_value_scopes.is_empty());
                assert_eq!(s.pending_vm_return_slots(), 0);
                assert_eq!(
                    s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
                    0
                );
                assert_eq!(s.engine.active_bytes(), 0);
                s.assert_maintained_memory_accounting();
            }
            Session::logical_profile_test_assert_quiescent();
        }
    }
}

#[test]
fn part_assignment_is_cancellable_during_descent_copy_and_publication() {
    use crate::runtime::{
        native_stack_guard::NativeStackEntry, render_association, vm::machine::probe::POLL_HOOK,
    };
    use std::cell::Cell;
    thread_local! {
        static POLLS: Cell<usize> = const { Cell::new(0) };
        static CANCEL: Cell<usize> = const { Cell::new(0) };
    }
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            POLL_HOOK.set(None);
        }
    }

    let _entry = NativeStackEntry::enter();
    let int = Expr::small_integer;
    let wide = render_association((1..=1024).map(|i| (int(i), int(i))).collect());
    let mut deep = int(0);
    for _ in 0..512 {
        deep = Expr::call(system_expr("List"), vec![deep]);
    }
    let deep = render_association(vec![(int(1), deep)]);
    for (original, path, minimum) in [(wide, vec![int(-1)], 10), (deep, vec![int(1); 513], 7)] {
        let run = |at| {
            let mut s = Session::new_suspension_vm();
            let owner = *expr_as_symbol(&Expr::symbol("tree")).unwrap();
            s.definitions.entry(owner).or_default().own_value = Some(original.clone());
            let epoch = s.evaluation_epoch;
            let admission = s.admit_association_part(&owner, false, &path).unwrap();
            let _ticket = s.request_cancel_handle();
            s.activate_pending_accepted_request().unwrap();
            s.begin_top_level_interrupt_budget();
            POLLS.set(0);
            CANCEL.set(at);
            assert!(POLL_HOOK.get().is_none());
            let _restore = Restore;
            POLL_HOOK.set(Some(|s| {
                POLLS.set(POLLS.get() + 1);
                if POLLS.get() == CANCEL.get() {
                    s.request_cancel_handle().cancel();
                }
            }));
            let result = s.finish_part_assignment(
                owner,
                admission,
                EvaluatedPartSelectors::from_evaluated(path.clone()),
                int(8),
            );
            let stored = s.definitions[&owner].own_value.as_ref().unwrap();
            if at == 0 {
                assert_eq!(result.unwrap(), int(8));
                assert_ne!(stored, &original);
                assert_eq!(s.evaluation_epoch, epoch + 1);
            } else {
                assert!(matches!(result, Err(EvalError::Cancelled)), "poll {at}");
                assert_eq!(POLLS.get(), at);
                assert_eq!(stored, &original);
                assert_eq!(s.evaluation_epoch, epoch);
            }
            POLLS.get()
        };
        // Calibrate against a complete write, then cancel at every poll,
        // including the last one between construction and publication.
        let polls = run(0);
        assert!(polls >= minimum, "only {polls} polls");
        for at in 1..=polls {
            run(at);
        }
    }
}
