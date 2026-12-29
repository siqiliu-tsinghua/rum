//! Observe the algorithm-owned roots without the kernel caller's raw
//! arguments masking an omitted prefix, pending entry, or sibling.
use super::*;
use library::{Cursor, Next};
use rum_core::Expr;
use rum_runtime::EvalError;
use rum_runtime::kernel_api::{AssociationEntryForm, FrameRootVisitor, system_expr};

#[derive(Default)]
struct Roots {
    expressions: Vec<String>,
    storage: Vec<(usize, usize)>,
}

impl FrameRootVisitor for Roots {
    fn visit_expr(&mut self, expr: &Expr) {
        self.expressions.push(expr.to_string());
    }
    fn visit_symbol(&mut self, _: &Symbol) {}
    fn visit_vm_capacity(&mut self, slots: usize, width: usize) {
        self.storage.push((slots, width));
    }
}

fn roots(c: &dyn Cursor) -> Roots {
    let mut seen = Roots::default();
    c.trace_roots(&mut seen);
    c.visit_capacity(&mut seen);
    seen
}

fn issued(s: &mut Session, mut step: Next) -> (Expr, Box<dyn Cursor>) {
    for _ in 0..32 {
        match step {
            Next::Run(c) => step = c.advance(s, None).unwrap(),
            Next::Call(call, c) => return (call, c),
            _ => panic!("expected an outstanding child"),
        }
    }
    panic!("cursor made no progress")
}

#[test]
fn finite_target_retains_parent_prefix_pending_entry_and_unvisited_siblings() {
    let mut s = Session::new_suspension_vm();
    crate::install_core(&mut s);
    let data = s.lower_text(
        "Association[before -> retained, middle -> {left, Association[k -> v, p :> first, q :> second, r -> tail], right}, after -> last]"
    ).unwrap();
    let args = vec![data, Expr::small_integer(3), Expr::small_integer(0)];
    let step = start(&mut s, Symbol::system("DeleteMissing"), args.into()).unwrap();
    let (call, c) = issued(&mut s, step);
    assert_eq!(call, Expr::symbol("first"));
    let live = roots(&*c);
    for name in [
        "before", "retained", "middle", "left", "right", "k", "v", "p", "first", "q", "second",
        "r", "tail", "after", "last",
    ] {
        assert!(
            live.expressions.iter().any(|e| e == name),
            "missing root {name}"
        );
    }
    assert_eq!(live.storage.len(), 4, "stack and all three branches");
    assert!(live.storage[0].0 >= 3);
    assert!(
        live.storage[1].0 > 3 && live.storage[3].0 > 4,
        "both association prefixes"
    );
    assert_eq!(live.storage[1].1, size_of::<AssociationEntryForm>());
    assert_eq!(live.storage[2].1, size_of::<Expr>());
    assert!(live.storage[2].0 > 3, "list prefix");
    assert_eq!(live.storage[3].1, size_of::<AssociationEntryForm>());
    let step = c
        .advance(&mut s, Some(Expr::call(system_expr("Missing"), vec![])))
        .unwrap();
    let (call, c) = issued(&mut s, step);
    assert_eq!(call, Expr::symbol("second"));
    let live = roots(&*c);
    assert!(!live.expressions.iter().any(|e| e == "p" || e == "first"));
    assert!(live.expressions.iter().any(|e| e == "q"));
    assert!(
        matches!(c.advance(&mut s, None), Err(EvalError::VmError(message)) if message.contains("DeleteMissing result slot"))
    );
}

#[test]
fn scan_roots_only_the_operator_and_unissued_postorder_suffix() {
    let mut s = Session::new_suspension_vm();
    crate::install_core(&mut s);
    let args = vec![
        Expr::symbol("visit"),
        s.lower_text("tree[leaf[a, b], branch[c]]").unwrap(),
        s.lower_text("{2}").unwrap(),
    ];
    let step = start(&mut s, Symbol::system("Scan"), args.into()).unwrap();
    let (call, c) = issued(&mut s, step);
    assert_eq!(call, s.lower_text("visit[a]").unwrap());
    let live = roots(&*c);
    assert_eq!(live.expressions, ["visit", "c", "b"]);
    assert_eq!(live.storage.len(), 1);
    assert!(live.storage[0].0 >= 3);
    assert_eq!(live.storage[0].1, size_of::<Expr>());
    let mut next = c.advance(&mut s, Some(Expr::small_integer(99))).unwrap();
    for name in ["b", "c"] {
        let (call, c) = issued(&mut s, next);
        assert_eq!(call, s.lower_text(&format!("visit[{name}]")).unwrap());
        next = c.advance(&mut s, Some(Expr::small_integer(99))).unwrap();
    }
    assert!(matches!(next, Next::Done(v) if v == system_expr("Null")));
}

#[test]
fn subset_map_preserves_saved_path_capacities() {
    let mut s = Session::new_suspension_vm();
    crate::install_core(&mut s);
    // MemoryConstrained counts the outer allocation and every saved
    // path, including spare slots, while the operator is outstanding.
    for (owner, spec, count, outer, inner) in [
        ("{1,2}", "{1,2}", 2, 4, 1),
        ("{1,2}", "1", 1, 4, 1),
        ("{1,2}", "All", 2, 4, 1),
        ("{{1,2},{3,4}}", "{{1,2},{2,1}}", 2, 4, 4),
        ("g[a,b,c,d]", "{1,-1}", 2, 4, 1),
        ("<|x->1,y->2|>", "Key[x]", 1, 4, 2),
        ("<|x->1,y->2|>", "{Key[x],Key[y]}", 2, 4, 2),
        ("<|x->{1,2},y->{3,4}|>", "{{Key[x],-1},{Key[y],1}}", 2, 4, 4),
        (
            "Hold[Association[x->1,y->2,x->3]]",
            "{{1,Key[x]},{1,Key[y]}}",
            2,
            4,
            4,
        ),
        ("Range[64]", "Range[64]", 64, 64, 1),
        ("Range[64]", "All", 64, 64, 1),
        // A single All grows by pushing paths, while a list of
        // selectors extends the outer vector one batch at a time.
        ("{1,2,3,4,5}", "All", 5, 8, 1),
        ("{1,2,3,4,5}", "{All}", 5, 5, 1),
        ("{1,2,3,4,5}", "{All,0}", 6, 10, 1),
        ("g[g[g[g[g[{1,2}]]]]]", "{{1,1,1,1,1}}", 1, 4, 5),
    ] {
        let args = vec![
            system_expr("Reverse"),
            s.eval_text(owner).unwrap().value,
            s.eval_text(spec).unwrap().value,
        ];
        let step = start(&mut s, Symbol::system("SubsetMap"), args.into()).unwrap();
        let (_, cursor) = issued(&mut s, step);
        let mut expected = vec![(outer, size_of::<Vec<isize>>())];
        expected.extend(std::iter::repeat_n((inner, size_of::<isize>()), count));
        assert_eq!(roots(&*cursor).storage, expected, "{owner} with {spec}");
    }
}
