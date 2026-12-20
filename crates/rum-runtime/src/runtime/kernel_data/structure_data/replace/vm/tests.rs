use super::*;

fn capacity(part: &Part) -> usize {
    struct Bytes(usize);
    impl FrameRootVisitor for Bytes {
        fn visit_expr(&mut self, _: &Expr) {}
        fn visit_symbol(&mut self, _: &Symbol) {}
        fn visit_vm_capacity(&mut self, count: usize, size: usize) {
            self.0 += count * size;
        }
    }
    let mut total = Bytes(0);
    part.visit_capacity(&mut total);
    total.0
}

#[test]
fn small_contests_need_no_claim_storage_during_selection_or_guard_evaluation() {
    check_contest_capacity(1, false);
    check_contest_capacity(15, false);
}

#[test]
fn contested_paths_charge_their_slots_during_selection_and_guard_evaluation() {
    check_contest_capacity(16, true);
}

fn check_contest_capacity(width: usize, indexed: bool) {
    let mut s = Session::new();
    let tree = vec!["a"; width].join(",");
    let Expr::Call { args, .. } = s
        .lower_text(&format!(
            "ReplacePart[{{{tree}}}, {{Span[All] :> (x /; True), 1 :> (y /; True)}}]"
        ))
        .unwrap()
    else {
        panic!("expected a call");
    };
    let mut step = Part::start(&mut s, &args).unwrap();
    let mut scan_bytes = 0;
    let mut selection_checked = false;
    loop {
        let part = match step {
            Step::Continue(part) | Step::Guard(_, _, part) => part,
            _ => panic!("expected exact positions followed by a guard"),
        };
        if let Phase::Select(_, _, claims) | Phase::Guard(_, _, claims) = &part.phase {
            assert_eq!(claims.is_some(), indexed, "{} targets", width + 1);
            let bytes = claims.as_deref().map_or(0, |table| {
                let (slots, claimed) = table;
                assert_eq!(slots.len(), width + 1);
                assert_eq!(slots[0], slots[width]);
                assert_ne!(slots[0], slots[1]);
                assert_eq!(claimed, &vec![false; width]);
                std::mem::size_of_val(table)
                    + slots.capacity() * size_of::<usize>()
                    + claimed.capacity() * size_of::<bool>()
            });
            assert_eq!(capacity(&part), scan_bytes + bytes);
            if matches!(part.phase, Phase::Guard(..)) {
                assert!(selection_checked);
                break;
            }
            selection_checked = true;
        } else {
            // Each target survives preparation, so only the claim storage can change.
            scan_bytes = capacity(&part);
        }
        step = part
            .advance(&mut s, None, &mut SymbolExprMap::default())
            .unwrap();
    }
}
