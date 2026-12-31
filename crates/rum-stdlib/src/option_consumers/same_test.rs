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

/// A direct occurrence in a suspension frame. Unlike a List or Rule
/// expression the SharedArgs root walk alone omits the vector backing.
#[derive(Clone)]
pub(crate) struct SameTestArgs(pub(crate) SharedArgs);

impl FrameRootTrace for SameTestArgs {
    fn trace_roots(&self, v: &mut dyn FrameRootVisitor) {
        self.0.trace_roots(v);
        rum_runtime::kernel_api::vm_reconstruct::library::visit_args(&self.0, v);
    }
}

#[derive(Clone, FrameRootTrace)]
pub(crate) struct FrozenSameTest {
    rule: SameTestArgs,
}

impl BorrowedSameTest<'_> {
    pub(crate) fn value(&self) -> &Expr {
        self.value
    }

    // Share the original two slots directly with the traced suspension frame.
    // Both the key and the value are roots. No borrowed view leaves re-entry.
    pub(crate) fn freeze(self) -> FrozenSameTest {
        FrozenSameTest {
            rule: SameTestArgs(SharedArgs::clone(self.rule)),
        }
    }
}

impl FrozenSameTest {
    pub(crate) fn borrow(&self) -> BorrowedSameTest<'_> {
        BorrowedSameTest {
            rule: &self.rule.0,
            value: self.value(),
        }
    }

    pub(crate) fn value(&self) -> &Expr {
        // The only constructor shares the immutable pair checked in same_test_rule.
        &self.rule.0[1]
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

/// The suffix stays in the caller's slots. Each group is one rule or one
/// nonempty list of rules. A malformed group ends the scan as a whole.
#[derive(Clone, Copy)]
pub(crate) struct SameTestOptions<'a>(&'a [Expr]);

pub(crate) fn split_same_test_options(
    args: &[Expr],
    min_data_args: usize,
) -> (&[Expr], SameTestOptions<'_>) {
    let mut start = args.len();
    while start > min_data_args {
        let group = group_rules(&args[start - 1]);
        if group.is_empty() || !group.iter().all(|expr| same_test_rule(expr).is_some()) {
            break;
        }
        start -= 1;
    }
    let (data, suffix) = args.split_at(start);
    (data, SameTestOptions(suffix))
}

fn group_rules(expr: &Expr) -> &[Expr] {
    if let Expr::Call { head, args } = expr {
        if is_system_symbol_name(head, heads::structure::LIST) {
            return args;
        }
    }
    std::slice::from_ref(expr)
}

impl<'a> SameTestOptions<'a> {
    pub(crate) fn iter(self) -> impl Iterator<Item = &'a Expr> + Clone {
        self.0.iter().flat_map(group_rules)
    }

    pub(crate) fn merge(
        self,
        session: &mut rum_runtime::Session,
        consumer: super::OptionConsumer,
        head: &Expr,
        args: &[Expr],
    ) -> Result<Expr, rum_runtime::EvalError> {
        let suffix = match self.0 {
            [one] => group_rules(one),
            flat if flat.iter().all(|rule| same_test_rule(rule).is_some()) => flat,
            _ => {
                return session.merged_same_test_groups(consumer, head, args, self.iter());
            }
        };
        session.merged_option_exprs_for_system_symbol(consumer, head, args, suffix)
    }
}

#[test]
fn borrowed_and_frozen_same_test_visit_the_original_rule_slots() {
    #[derive(Default)]
    struct Slots(Vec<*const Expr>, usize);

    impl FrameRootVisitor for Slots {
        fn visit_expr(&mut self, expr: &Expr) {
            self.0.push(expr);
        }

        fn visit_vm_capacity(&mut self, slots: usize, width: usize) {
            self.1 += slots * width;
        }

        fn visit_symbol(&mut self, _: &rum_core::Symbol) {
            panic!("the pair consists of two expression slots");
        }
    }

    let mut contents = Vec::with_capacity(12);
    contents.extend([Expr::string("SameTest"), Expr::string("x".repeat(8192))]);
    let rule = Expr::call(Expr::system_symbol("Rule"), contents);
    let Expr::Call { args, .. } = &rule else {
        panic!("expected a rule");
    };
    let slots = [&args[0] as *const Expr, &args[1] as *const Expr];
    let owner = args.downgrade();
    let borrowed = same_test_rule(&rule).unwrap();
    assert!(std::ptr::eq(borrowed.value(), &args[1]));
    let frozen = borrowed.freeze();
    assert!(SharedArgs::ptr_eq(&frozen.rule.0, args));
    drop(rule);
    assert!(owner.is_alive());

    let mut visited = Slots::default();
    frozen.trace_roots(&mut visited);
    assert_eq!(visited.0, slots);
    let header = 2 * size_of::<usize>() + size_of::<Vec<Expr>>();
    assert_eq!(visited.1, header + 10 * size_of::<Expr>());
    assert!(std::ptr::eq(frozen.value(), slots[1]));
    drop(frozen);
    assert!(!owner.is_alive());
}

#[test]
fn borrowed_suffix_preserves_original_slots_order_and_stopping_rule() {
    fn list(items: Vec<Expr>) -> Expr {
        Expr::call(Expr::system_symbol("List"), items)
    }
    let first = Expr::call(
        Expr::system_symbol("Rule"),
        vec![Expr::string("SameTest"), Expr::string("x".repeat(8192))],
    );
    let second = Expr::call(
        Expr::system_symbol("RuleDelayed"),
        vec![Expr::system_symbol("SameTest"), Expr::symbol("last")],
    );
    for stop in [
        list(vec![]),
        list(vec![first.clone(), Expr::string("bad")]),
        list(vec![list(vec![first.clone()])]),
    ] {
        let args = [
            first.clone(),
            stop,
            first.clone(),
            list(vec![second.clone(), first.clone()]),
            second.clone(),
        ];
        let (data, suffix) = split_same_test_options(&args, 1);
        assert_eq!(data, &args[..2]);
        let Expr::Call { args: inner, .. } = &args[3] else {
            panic!()
        };
        let original = [&args[2], &inner[0], &inner[1], &args[4]];
        let observed = suffix.iter().collect::<Vec<_>>();
        assert_eq!(observed, original);
        for (item, source) in observed.into_iter().zip(original) {
            assert!(std::ptr::eq(item, source), "suffix scan copied a rule");
        }
    }
    let args = [first, second];
    for minimum in [1, 2, 3] {
        let (data, suffix) = split_same_test_options(&args, minimum);
        assert_eq!(data, &args[..minimum.min(args.len())]);
        assert_eq!(suffix.iter().count(), args.len().saturating_sub(minimum));
    }
}
