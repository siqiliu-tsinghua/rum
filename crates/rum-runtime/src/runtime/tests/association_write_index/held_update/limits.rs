use super::*;

pub(super) fn pending(
    s: &mut Session,
    owner: Symbol,
    path: Vec<Expr>,
) -> Result<crate::runtime::definitions::VmHeldUpdate, EvalError> {
    let mut part = vec![Expr::Atom(Atom::Symbol(owner))];
    part.extend_from_slice(&path);
    let args = SharedArgs::new(vec![
        Expr::call(system_expr("Part"), part),
        system_expr("Identity"),
    ]);
    let selectors = EvaluatedPartSelectors::from_evaluated(path);
    let Ok((store, _)) =
        s.vm_held_update(Symbol::system("ApplyTo"), &args, Some((owner, selectors)))?
    else {
        panic!("expected pending ApplyTo");
    };
    Ok(store)
}

#[test]
fn pending_update_traces_the_snapshot_operand_and_selector_once() {
    use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};

    #[derive(Default)]
    struct Roots {
        values: Vec<Expr>,
        owners: Vec<Symbol>,
        bytes: usize,
    }
    impl FrameRootVisitor for Roots {
        fn visit_expr(&mut self, value: &Expr) {
            self.values.push(value.clone());
        }
        fn visit_symbol(&mut self, owner: &Symbol) {
            self.owners.push(*owner);
        }
        fn visit_vm_capacity(&mut self, count: usize, width: usize) {
            self.bytes += count * width;
        }
    }

    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let owner = install_association(&mut s, "data", 1..=32);
    let old = current_own_value(&s, &owner);
    let selector = Expr::small_integer(-2);
    let store = pending(&mut s, owner, vec![selector.clone()]).unwrap();
    install_association(&mut s, "data", 4..=5);
    let mut roots = Roots::default();
    store.trace_roots(&mut roots);
    store.visit_capacity(&mut roots);
    assert_eq!(roots.owners, [owner]);
    assert_eq!(roots.values, [old, selector, system_expr("Identity")]);
    // All occupied elements have already been visited as expression roots.
    assert_eq!(
        roots.bytes,
        size_of_val(&store) + 2 * size_of::<usize>() + size_of::<Vec<Expr>>()
    );
}

#[test]
fn scratch_and_output_limits_do_not_publish_partial_rules() {
    let _entry = NativeStackEntry::enter();
    for (selector, required) in [(Expr::small_integer(1), 35), (system_expr("All"), 97)] {
        let mut s = session();
        let owner = install_association(&mut s, "data", 1..=32);
        let before = own_args_ptr_key(&s, &owner);
        let epoch = s.evaluation_epoch;
        s.current_memory_limit = Some(usize::MAX);
        s.note_accounting_arm();
        let limit =
            s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
        s.current_memory_limit = Some(limit);
        s.enforce_active_memory_limit_for_projected_bytes(0)
            .unwrap();
        assert!(matches!(pending(&mut s,owner,vec![selector.clone()]),
                         Err(EvalError::MemoryConstraintExceeded{limit:n}) if n==limit));
        s.current_memory_limit = Some(usize::MAX);
        let store = pending(&mut s, owner, vec![selector.clone()]).unwrap();
        s.resource_limits.generated_element_limit = required - 1;
        assert!(matches!(store.commit(&mut s, Expr::small_integer(99)),
                         Err(EvalError::GeneratedElementLimitExceeded{limit}) if limit==required-1));
        assert_eq!(own_args_ptr_key(&s, &owner), before);
        assert_eq!(s.evaluation_epoch, epoch);
        // One shared Rule head, 32 retained positions, one pair per write.
        s.resource_limits.generated_element_limit = required;
        let store = pending(&mut s, owner, vec![selector]).unwrap();
        store.commit(&mut s, Expr::small_integer(99)).unwrap();
        assert_ne!(own_args_ptr_key(&s, &owner), before);
        assert_ne!(s.evaluation_epoch, epoch);
    }
}

#[test]
fn scalar_and_grouped_publication_release_deep_ancestors_iteratively() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let _entry = NativeStackEntry::enter();
            const PAIRS: usize = 2048;
            let int = Expr::small_integer;
            let mut s = session();
            let owner = Symbol::new(GLOBAL_CONTEXT, "a");
            for last in [int(1), system_expr("All")] {
                let mut tree = int(1);
                for _ in 0..PAIRS {
                    tree = render_association(vec![(
                        int(2),
                        Expr::call(system_expr("List"), vec![tree]),
                    )]);
                }
                s.definitions.entry(owner).or_default().own_value = Some(tree);
                let mut path = vec![int(1); 2 * PAIRS - 1];
                path.push(last);
                let store = pending(&mut s, owner, path).unwrap();
                store.commit(&mut s, int(8)).unwrap();
                let mut node = s
                    .definitions
                    .get_mut(&owner)
                    .unwrap()
                    .own_value
                    .take()
                    .unwrap();
                for _ in 0..PAIRS {
                    let Expr::Call { head, args } = node else {
                        panic!("lost association")
                    };
                    assert!(is_system_symbol_name(&head, "Association"));
                    let (key, list) = flat_association_rule_parts(&args[0]).unwrap();
                    assert_eq!(*key, int(2));
                    let Expr::Call { head, args } = list else {
                        panic!("lost list")
                    };
                    assert!(is_system_symbol_name(head, "List"));
                    node = args[0].clone();
                }
                assert_eq!(node, int(8));
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn pending_association_releases_its_snapshot_on_resume_or_cancel() {
    use crate::runtime::debug_tools::resources::MemoryOwner;
    let _entry = NativeStackEntry::enter();
    for cancel in [false, true] {
        let mut s = session();
        let owner = install_association(&mut s, "a", 1..=32);
        let alias = current_own_value(&s, &owner);
        s.resource_limits.eval_memory_limit = Some(usize::MAX);
        let input = s.eval_request(
            r#"ApplyTo[a[[(InputString["selector"];-1)]], Function[v,(InputString["update"];v+1)]]"#,
        );
        for (i, prompt) in ["selector", "update"].into_iter().enumerate() {
            let request = s.pending_input_request().unwrap();
            assert_eq!(request.prompt, prompt);
            s.assert_maintained_memory_accounting();
            let pending = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
            assert!(pending > 0);
            assert_eq!(s.engine.active_bytes(), 0);
            assert_eq!(current_own_value(&s, &owner), alias);
            if i == 0 {
                assert!(input.is_err());
                assert!(s.resume_eval_request_with_input("first").is_err());
            }
        }
        if cancel {
            s.request_cancel_handle().cancel();
            s.finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
            assert_eq!(current_own_value(&s, &owner), alias);
        } else {
            let result = s.resume_eval_request_with_input("second").unwrap();
            assert_eq!(result.value, Expr::small_integer(33));
            let current = current_own_value(&s, &owner);
            let key = &[Expr::small_integer(32)];
            assert_eq!(
                s.apply_association_to_args(&current, key),
                Some(Expr::small_integer(33))
            );
            assert_eq!(
                s.apply_association_to_args(&alias, key),
                Some(Expr::small_integer(32))
            );
        }
        s.assert_maintained_memory_accounting();
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
            0
        );
        assert_eq!(s.engine.active_bytes(), 0);
    }
}
