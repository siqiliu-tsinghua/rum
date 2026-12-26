use super::*;
use std::hash::{Hash, Hasher};

#[test]
fn symbols_are_compact_lifetime_free_and_hash_one_integer() {
    fn assert_handle<T: 'static + Copy + Send + Sync>() {}
    assert_handle::<Symbol>();
    assert_eq!(std::mem::size_of::<Symbol>(), 24);

    #[derive(Default)]
    struct Words(Vec<u64>);
    impl Hasher for Words {
        fn write(&mut self, _: &[u8]) {
            panic!("hashing a symbol must not read its spelling");
        }
        fn write_u64(&mut self, value: u64) {
            self.0.push(value);
        }
        fn finish(&self) -> u64 {
            self.0[0]
        }
    }
    let mut hash = Words::default();
    for symbol in [
        Symbol::from_name("persistent"),
        Symbol::with_identity("Global`", "persistent", 1),
    ] {
        symbol.hash(&mut hash);
    }
    assert_eq!(hash.0.len(), 2);
    assert_ne!(hash.0[0], hash.0[1]);
}

#[test]
fn repeated_imports_intern_one_text_for_all_generations() {
    let name = String::from("repeatedNameForSnapshot");
    let rows: Vec<_> = (0..1024)
        .map(|generation| ("SnapshotTest`", name.as_str(), generation))
        .collect();
    let first = Symbol::intern_snapshot_symbols(&rows).unwrap();
    assert_eq!(first.len(), rows.len());
    let second = Symbol::intern_snapshot_symbols(&rows).unwrap();
    assert_eq!(first, second);
    assert_eq!(first[0], Symbol::new("SnapshotTest`", &name));
    for (i, symbol) in second.iter().enumerate() {
        assert_eq!(symbol.identity().unwrap_or(0), i as u64);
        assert_eq!(symbol.interned_id(), first[0].interned_id());
        assert!(std::ptr::eq(first[0].text, symbol.text));
    }
    let interner = symbol_interner().lock().unwrap();
    assert_eq!(
        interner
            .pairs
            .values()
            .filter(|text| text.context == "SnapshotTest`")
            .count(),
        1
    );
}

#[test]
fn dense_intern_capacity_is_checked_before_a_batch() {
    let max = u32::MAX as usize;
    assert_eq!(checked_capacity(max - 1, 1), Some(u32::MAX));
    assert_eq!(checked_capacity(max - 1, 2), None);
    assert_eq!(checked_capacity(usize::MAX, 1), None);
    assert!(Symbol::intern_snapshot_symbols(&[]).unwrap().is_empty());
}
