use super::*;
use rum_runtime::kernel_api::vm_reconstruct::library::Next;

#[derive(Default)]
pub(super) struct Seen {
    pub(super) roots: usize,
    pub(super) bytes: usize,
    capacities: Vec<(usize, usize)>,
}

impl FrameRootVisitor for Seen {
    fn visit_expr(&mut self, _: &Expr) {
        self.roots += 1;
    }
    fn visit_symbol(&mut self, _: &rum_core::Symbol) {}
    fn visit_vm_capacity(&mut self, slots: usize, width: usize) {
        self.bytes += slots * width;
        self.capacities.push((slots, width));
    }
}

#[test]
fn option_cursor_argument_spare_is_separate_from_roots() {
    let mut s = installed(None);
    let mut values = Vec::new();
    for slots in [2, 258] {
        let mut call = Vec::with_capacity(slots);
        call.extend([s.lower_text("{1}").unwrap(), s.lower_text("{2}").unwrap()]);
        let Ok(Next::Run(cursor)) = vm::start(&mut s, OptionConsumer::ContainsExactly, call.into())
        else {
            panic!("option reader did not run");
        };
        let mut seen = Seen::default();
        cursor.trace_roots(&mut seen);
        cursor.visit_capacity(&mut seen);
        assert!(seen.roots >= 2);
        values.push((seen.roots, seen.bytes));
    }
    assert_eq!(values[0].0, values[1].0);
    assert_eq!(values[1].1 - values[0].1, 256 * size_of::<Expr>());
    assert!(values[0].1 >= 2 * size_of::<usize>() + size_of::<Vec<Expr>>());
}

#[test]
fn vm_run_reports_each_destination_row_and_both_sides() {
    let mut s = installed(Some(AMPLE));
    for (m, n) in [(0, 0), (0, 127), (133, 0), (1, 3), (19, 17)] {
        let list = |count| Expr::call(system_expr("List"), vec![Expr::small_integer(1); count]);
        let args = SharedArgs::new(vec![list(m), list(n)]);
        let opts = [Expr::call(
            system_expr("Rule"),
            vec![system_expr("SameTest"), system_expr("StopPair")],
        )];
        let Ok(Next::Run(cursor)) =
            vm::finish_options(&mut s, OptionConsumer::ContainsExactly, args, &opts)
        else {
            panic!("missing matrix cursor");
        };
        let mut seen = Seen::default();
        cursor.trace_roots(&mut seen);
        cursor.visit_capacity(&mut seen);
        assert_eq!(seen.roots, m + n + 1);
        let mut expected = vec![
            (m, size_of::<Expr>()),
            (n, size_of::<Expr>()),
            (m, size_of::<Vec<bool>>()),
        ];
        expected.extend(std::iter::repeat_n((n, size_of::<bool>()), m));
        assert_eq!(seen.capacities, expected);
        // A direct cursor call is outside a request. Repeat through an
        // armed request to check its preallocation grant.
        let (events, _) = run(VM, m, n, AMPLE);
        let bytes = size_of_val(cursor.as_ref())
            + seen.bytes
            + seen.roots * size_of::<Expr>()
            + SYSTEM_CONTEXT.len()
            + "StopPair".len();
        assert_eq!((events[2].0, events[2].1), ("grant", bytes));
    }
    // Synthetic spare capacity cannot be covered by a len-based formula.
    let mut rows = Vec::with_capacity(11);
    rows.extend([Vec::with_capacity(1), Vec::with_capacity(7)]);
    let mut seen = Seen::default();
    matrix::visit(&rows, &mut seen);
    assert_eq!(
        seen.capacities,
        [(11, size_of::<Vec<bool>>()), (1, 1), (7, 1)]
    );
    assert_eq!(matrix::actual(&rows), Some(11 * size_of::<Vec<bool>>() + 8));
    assert_eq!(matrix::storage(usize::MAX, 0), None);
    assert_eq!(matrix::storage(2, usize::MAX), None);
    assert_eq!(matrix::storage(0, usize::MAX), Some(0));
}

#[test]
fn vm_duplicate_side_also_needs_a_grant() {
    let run = |limit| {
        let mut s = installed(Some(limit));
        let response = s
            .eval_request("DuplicateFreeQ[Range[4096],SameTest->(True &)]")
            .unwrap();
        (s.test_take_relation_events(), response)
    };
    let (events, response) = run(AMPLE);
    assert_eq!(response.value, system_expr("False"));
    let (site, need, _, s, r) = events[1];
    assert_eq!(site, "grant");
    assert!(need >= size_of::<DuplicateFreeSameTestState>() + 8192 * size_of::<Expr>());
    assert_eq!(events[2].0, "side reserve");
    let (short, answer) = run(s + r + need - 1);
    assert_eq!(names(&short), ["vm handler", "refusal"]);
    assert_eq!(answer.termination, Some(EvalTerminationReason::MemoryLimit));
    let (exact, _) = run(s + r + need);
    assert_eq!(
        names(&exact)[..4],
        ["vm handler", "grant", "side reserve", "side copied"]
    );
}
