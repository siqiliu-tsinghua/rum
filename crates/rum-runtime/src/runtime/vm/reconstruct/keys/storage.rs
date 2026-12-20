use super::*;

// Each candidate has one zero-valued slot. Count it wherever the matcher keeps
// it, including untried branches and the current value test. Positive exact
// keys and the blank value patterns introduce no zeroes.
#[derive(Default)]
struct CandidateSlots(usize);

impl FrameRootVisitor for CandidateSlots {
    fn visit_expr(&mut self, e: &Expr) {
        self.0 += usize::from(*e == Expr::small_integer(0));
    }
    fn visit_symbol(&mut self, _: &Symbol) {}
}

fn first_hit_slots(width: i64, keys: i64) -> usize {
    let s = Session::new();
    let rules = (1..=width)
        .map(|i| {
            Expr::call(
                system_expr("Rule"),
                vec![Expr::small_integer(i), Expr::small_integer(0)],
            )
        })
        .collect();
    let entries = (1..=keys)
        .map(|i| {
            (
                MatcherNode::Exact(Expr::small_integer(i)),
                MatcherNode::Blank {
                    head_constraint: Some(system_expr("Integer")),
                },
                false,
            )
        })
        .collect();
    let mut c = Reconstruction::with_work(Work::Boolean, 0);
    c.matched = true;
    c.work.push(Work::Match(Test::Node(
        MatcherNode::KeyValuePattern(entries),
        Expr::call(system_expr("Association"), rules),
    )));
    let mut values = Vec::new();
    let mut attempted = 0;
    let mut slots = CandidateSlots::default();
    while let Some(Work::Match(test)) = c.work.pop() {
        if matches!(test, Test::Node(MatcherNode::Exact(_), _)) {
            attempted += 1;
            // Sample at the deepest first hit, with every earlier retry live.
            if attempted == keys {
                c.trace_roots(&mut slots);
            }
        }
        c.test(&s, test, &mut values).unwrap();
    }
    assert!(c.matched);
    assert_eq!(attempted, keys);
    slots.0
}

#[test]
fn single_key_first_hit_keeps_only_one_candidate_table() {
    assert_eq!(first_hit_slots(1, 1), 1);
    assert_eq!(first_hit_slots(512, 1), 513);
}

#[test]
fn many_first_hits_keep_only_one_candidate_table() {
    assert_eq!(first_hit_slots(80, 80), 81);
}

#[test]
fn single_key_miss_reuses_one_retry_slot_without_marking_positions() {
    let s = Session::new();
    let mut c = Reconstruction::with_work(Work::Boolean, 0);
    c.matched = true;
    // Skip position zero so even the first attempt would allocate a bitmap
    // if we marked positions for a terminal pattern.
    let candidates = (0..=512)
        .map(|i| AssociationEntryForm {
            key: Expr::small_integer(i),
            value: Expr::small_integer(i),
            delayed: i == 0,
        })
        .collect();
    let miss = MatcherNode::Exact(Expr::small_integer(-1));
    c.key_entry(Keys::new(vec![(miss.clone(), miss, false)], candidates));
    let mut retries = 0;
    let mut previous = None;
    let mut values = Vec::new();
    while let Some(Work::Match(test)) = c.work.pop() {
        if let Test::KeyRetry(keys) = &test {
            assert_eq!(keys.occupied.capacity(), 0);
            assert_eq!(keys.trail.capacity(), 1);
            let slot = keys.trail.as_ptr();
            assert_eq!(*previous.get_or_insert(slot), slot);
            retries += 1;
        }
        c.test(&s, test, &mut values).unwrap();
    }
    assert_eq!(retries, 511);
    assert!(!c.matched);
}

#[derive(Default)]
struct Storage {
    bytes: usize,
    exprs: Vec<Expr>,
    symbols: Vec<Symbol>,
}

impl FrameRootVisitor for Storage {
    fn visit_expr(&mut self, e: &Expr) {
        self.exprs.push(e.clone());
    }
    fn visit_symbol(&mut self, name: &Symbol) {
        self.symbols.push(*name);
    }
    fn visit_vm_capacity(&mut self, count: usize, size: usize) {
        self.bytes += count * size;
    }
}

fn pending_choice(collect: bool) -> (Reconstruction, usize) {
    let mut c = Reconstruction::with_work(Work::Boolean, 0);
    c.matched = true;
    c.bindings
        .insert(Symbol::system("outer"), Expr::string("bound"));
    if collect {
        c.collection = Some(Default::default());
    }
    // First eligible rule is at 64 and fails the key test. 65 remains
    // available. Include spare slots, a nested matcher and an outer binding.
    let blank = MatcherNode::Blank {
        head_constraint: None,
    };
    let mut patterns = Vec::with_capacity(5);
    patterns.push((
        MatcherNode::Exact(Expr::small_integer(65)),
        blank.clone(),
        true,
    ));
    patterns.push((
        MatcherNode::Named {
            name: Symbol::system("inner"),
            inner: Box::new(blank.clone()),
        },
        blank,
        false,
    ));
    let mut candidates = Vec::with_capacity(90);
    candidates.extend((0..66).map(|i| AssociationEntryForm {
        key: Expr::small_integer(i),
        value: Expr::small_integer(100 + i),
        delayed: i >= 64,
    }));
    let table_bytes = size_of::<Table>()
        + 2 * size_of::<usize>()
        + patterns.capacity() * size_of::<Pattern>()
        + candidates.capacity() * size_of::<AssociationEntryForm>()
        + size_of::<MatcherNode>();
    c.key_entry(Keys::new(patterns, candidates));
    (c, table_bytes)
}

#[test]
fn continuation_and_retry_charge_the_table_bits_and_saved_bindings() {
    let (mut c, table_bytes) = pending_choice(false);
    let s = Session::new();
    let mut values = Vec::new();
    let mut observed = Vec::new();
    while let Some(Work::Match(test)) = c.work.pop() {
        if let Test::Keys(Some(keys)) | Test::KeyRetry(keys) = &test {
            observed.push(matches!(test, Test::KeyRetry(_)));
            assert_eq!(keys.occupied, [0, 1]);
            let (next, bindings) = keys.trail[0].retry.as_ref().unwrap();
            assert_eq!(*next, 65);
            assert!(bindings.capacity() > 0);
            let mut storage = Storage::default();
            test.trace_roots(&mut storage);
            test.visit_capacity(&mut storage);
            assert_eq!(
                storage.bytes,
                table_bytes
                    + keys.occupied.capacity() * size_of::<u64>()
                    + keys.trail.capacity() * size_of::<Selection>()
                    + bindings.capacity() * size_of::<(Symbol, Expr)>()
            );
            assert_eq!(storage.exprs.len(), 2 * 66 + 2);
            assert!(storage.exprs.contains(&Expr::string("bound")));
            assert!(storage.exprs.contains(&Expr::small_integer(165)));
            assert_eq!(
                storage.symbols,
                [Symbol::system("inner"), Symbol::system("outer")]
            );
            if observed.len() == 2 {
                break;
            }
        }
        c.test(&s, test, &mut values).unwrap();
    }
    assert_eq!(observed, [false, true]);
}

#[test]
fn collection_shares_the_table_and_charges_its_saved_cursor() {
    let (c, table_bytes) = pending_choice(true);
    let Work::Match(Test::Keys(Some(keys))) = &c.work[1] else {
        panic!("missing active key suffix");
    };
    assert_eq!(Arc::strong_count(&keys.table), 2);
    assert!(keys.trail.is_empty());
    let mut saved = Storage::default();
    let collection = c.collection.as_ref().unwrap();
    collection.visit_capacity(&mut saved);
    collection.trace_roots(&mut saved);
    assert!(saved.exprs.contains(&Expr::small_integer(165)));
    // Same Choice storage, bindings and suffix, with an empty branch payload.
    let mut control = Reconstruction::with_work(Work::Boolean, 0);
    control.collection = Some(Default::default());
    control.save_choices(Branches::Ready(Vec::new()), c.bindings.clone());
    let mut empty = Storage::default();
    control
        .collection
        .as_ref()
        .unwrap()
        .visit_capacity(&mut empty);
    assert_eq!(saved.bytes - empty.bytes, size_of::<Keys>() + table_bytes);
}
