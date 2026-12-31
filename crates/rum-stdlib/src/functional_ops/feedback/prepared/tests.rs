use super::*;
use std::sync::Arc;

#[derive(Default)]
struct Visits {
    symbols: Vec<Symbol>,
    values: Vec<Expr>,
    bytes: usize,
}

impl FrameRootVisitor for Visits {
    fn visit_expr(&mut self, value: &Expr) {
        self.values.push(value.clone());
    }

    fn visit_symbol(&mut self, name: &Symbol) {
        self.symbols.push(*name);
    }

    fn visit_vm_capacity(&mut self, slots: usize, slot_bytes: usize) {
        self.bytes += slots * slot_bytes;
    }
}

#[test]
fn saved_feedback_answer_owns_the_cursor_until_transfer() {
    fn one(index: i64, capacity: usize) -> Vec<Expr> {
        let mut values = Vec::with_capacity(capacity);
        values.push(Expr::small_integer(index));
        values
    }

    let args: SharedArgs = one(2, 5).into();
    let items: SharedArgs = one(5, 8).into();
    let history = one(7, 13);
    assert!(args.capacity() > args.len() && items.capacity() > items.len());
    // Live expressions in SharedArgs have their usual graph charge.
    // Only their spare slots, both Arc allocations and the entire history
    // backing belong to the extra capacity charge. The Arc<Prepared> heap
    // shell is traced by the state itself, wherever the state is traced.
    let slots = args.capacity() + items.capacity() - 2 + history.capacity();
    let allocations = 2 * (size_of::<Vec<Expr>>() + 2 * size_of::<usize>());
    let arc_shell = 2 * size_of::<usize>() + size_of::<Prepared>();
    let name = Symbol::system("FoldPair");
    let answer = FeedbackAnswer::new(Arc::new(Prepared {
        name,
        fallback: Some(Expr::small_integer(1)),
        args,
        fold: Fold {
            function: Expr::small_integer(3),
            secondary: Some(Expr::small_integer(4)),
            items,
            index: 0,
            end: 1,
            implicit_limit: false,
            current: Some(Expr::small_integer(6)),
            history,
            width: 1,
            stride: 1,
            tail: 0,
            phase: Phase::Project,
            output: Some(Expr::small_integer(8)),
        },
    }));
    let mut before = Visits::default();
    answer.trace_roots(&mut before);
    assert_eq!(before.symbols, [name]);
    assert_eq!(
        before.values,
        (1..=8).map(Expr::small_integer).collect::<Vec<_>>()
    );
    assert_eq!(
        before.bytes,
        allocations + slots * size_of::<Expr>() + arc_shell
    );

    let cursor = answer.state.lock().unwrap().take().unwrap();
    let mut after = Visits::default();
    answer.trace_roots(&mut after);
    assert!(after.values.is_empty() && after.symbols.is_empty());
    assert_eq!(after.bytes, 0);
    let mut transferred = Visits::default();
    cursor.trace_roots(&mut transferred);
    assert_eq!(transferred.values, before.values);
    assert_eq!(transferred.symbols, before.symbols);
    assert_eq!(transferred.bytes, before.bytes);
}
