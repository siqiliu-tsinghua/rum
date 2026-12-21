//! The active comparison borrows the selected RHS throughout option re-entry.
//! Only a real input stop needs an owner beyond that call. The scans use
//! qualified accessors so the retention census can resolve their targets.
use rum_core::{Atom, Expr, SharedArgs, heads};
use rum_runtime::kernel_api::{
    FrameRootTrace, FrameRootVisitor, RetainedOptions, expr_as_string, is_system_symbol_name,
};

pub(crate) struct BorrowedSameTest<'a> {
    rule: &'a SharedArgs,
    value: &'a Expr,
}

#[derive(Clone, FrameRootTrace)]
pub(crate) struct FrozenSameTest(SharedArgs);

impl BorrowedSameTest<'_> {
    pub(crate) fn value(&self) -> &Expr {
        self.value
    }

    // Share the original two slots directly with the traced suspension frame.
    // Both the key and the value are roots. No borrowed view leaves re-entry.
    pub(crate) fn freeze(self) -> FrozenSameTest {
        FrozenSameTest(SharedArgs::clone(self.rule))
    }
}

impl FrozenSameTest {
    pub(crate) fn value(&self) -> &Expr {
        // The only constructor shares the immutable pair checked in same_test_rule.
        &self.0[1]
    }
}

fn same_test_rule(expr: &Expr) -> Option<BorrowedSameTest<'_>> {
    let Expr::Call { head, args } = expr else {
        return None;
    };
    let [key, value] = args.as_ref() else {
        return None;
    };
    if !(is_system_symbol_name(head, "Rule") || is_system_symbol_name(head, "RuleDelayed")) {
        return None;
    }
    let name = match key {
        Expr::Atom(Atom::Symbol(symbol)) => rum_core::Symbol::name(symbol),
        _ => expr_as_string(key)?,
    };
    (name == "SameTest").then_some(BorrowedSameTest { rule: args, value })
}

pub(crate) fn effective_same_test(
    option_exprs: RetainedOptions<'_>,
) -> Option<BorrowedSameTest<'_>> {
    let mut same_test = None;
    for expr in option_exprs {
        same_test = Some(same_test_rule(expr)?);
    }
    let test = same_test?;
    (!is_system_symbol_name(test.value, "Automatic")).then_some(test)
}

// These suffix rules are ordinary call inputs, collected before the retained
// option loop. Preserve group order, including overrides within a list.
pub(crate) fn split_same_test_options(args: &[Expr], min_data_args: usize) -> (&[Expr], Vec<Expr>) {
    let mut option_start = args.len();
    let mut suffix_groups = Vec::<Vec<Expr>>::new();

    while option_start > min_data_args {
        let Some(entries) = same_test_option_entries(&args[option_start - 1]) else {
            break;
        };
        suffix_groups.push(entries);
        option_start -= 1;
    }

    suffix_groups.reverse();
    let explicit_options = suffix_groups.into_iter().flatten().collect();
    (&args[..option_start], explicit_options)
}

fn same_test_option_entries(expr: &Expr) -> Option<Vec<Expr>> {
    if same_test_rule(expr).is_some() {
        return Some(vec![expr.clone()]);
    }

    let Expr::Call { head, args } = expr else {
        return None;
    };
    if !is_system_symbol_name(head, heads::structure::LIST) || args.is_empty() {
        return None;
    }

    let mut entries = Vec::new();
    for arg in args {
        same_test_rule(arg)?;
        entries.push(arg.clone());
    }
    Some(entries)
}

#[test]
fn borrowed_and_frozen_same_test_visit_the_original_rule_slots() {
    #[derive(Default)]
    struct Slots(Vec<*const Expr>);

    impl FrameRootVisitor for Slots {
        fn visit_expr(&mut self, expr: &Expr) {
            self.0.push(expr);
        }

        fn visit_symbol(&mut self, _: &rum_core::Symbol) {
            panic!("the pair consists of two expression slots");
        }
    }

    let rule = Expr::call(
        Expr::system_symbol("Rule"),
        vec![Expr::string("SameTest"), Expr::string("x".repeat(8192))],
    );
    let Expr::Call { args, .. } = &rule else {
        panic!("expected a rule");
    };
    let slots = [&args[0] as *const Expr, &args[1] as *const Expr];
    let owner = args.downgrade();
    let borrowed = same_test_rule(&rule).unwrap();
    assert!(std::ptr::eq(borrowed.value(), &args[1]));
    let frozen = borrowed.freeze();
    assert!(SharedArgs::ptr_eq(&frozen.0, args));
    drop(rule);
    assert!(owner.is_alive());

    let mut visited = Slots::default();
    frozen.trace_roots(&mut visited);
    assert_eq!(visited.0, slots);
    assert!(std::ptr::eq(frozen.value(), slots[1]));
    drop(frozen);
    assert!(!owner.is_alive());
}
