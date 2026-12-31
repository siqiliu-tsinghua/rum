use super::super::source;
use super::*;

#[test]
fn consumer_evidence_is_exact() {
    verify(source::production());
}

#[test]
fn consumers_reject_missing_duplicate_redirected_or_edited_evidence() {
    let source = source::production();
    for line in rows(INVENTORY) {
        let id = line.split('\t').next().unwrap();
        let missing = INVENTORY.replace(line, "");
        assert!(reconcile(source, &missing).unwrap_err().contains("removed"));
        let duplicate = format!("{INVENTORY}\n{line}");
        assert!(
            reconcile(source, &duplicate)
                .unwrap_err()
                .contains("duplicate")
        );
        for field in 0..7 {
            let mut columns: Vec<_> = line.split('\t').collect();
            for replacement in ["", "other"] {
                columns[field] = replacement;
                let bad = INVENTORY.replace(line, &columns.join("\t"));
                assert_ne!(bad, INVENTORY);
                let red = reconcile(source, &bad).unwrap_err();
                assert!(
                    red.contains(match (field, replacement) {
                        (_, "") => "nonempty",
                        (0, _) => "unknown",
                        (3, _) => "source anchor",
                        _ => "claimed covered",
                    }),
                    "{id} field {field}: {red}"
                );
            }
        }
    }
    let obligations = include_str!("../inventory/obligations.tsv");
    for entry in EXPECTED {
        for declaration in entry.declarations {
            let row = rows(obligations)
                .find(|row| row.starts_with(&format!("N:{declaration}\t")))
                .unwrap();
            let bad = obligations.replace(row, &row.replace(entry.id, "C01"));
            assert_ne!(bad, obligations);
            assert!(links(&bad).unwrap_err().contains("stale consumer link"));
        }
    }
    links(obligations).unwrap();
    reconcile(source, INVENTORY).unwrap();
}

#[test]
fn same_test_cannot_escape_through_a_consumer_or_the_shared_selector() {
    let mut source = source::production().clone();
    for id in EXPECTED
        .iter()
        .filter(|e| e.status == "Borrowed")
        .flat_map(|e| e.functions)
    {
        let original = resolve::function(&source, id).unwrap().body.clone();
        let set = "let same_test = effective_same_test(option_exprs);";
        let changed = original.replace(set, &format!(
            "{set} let _copy = same_test.as_ref().map(|test| {{ let value = test.value(); value.clone() }});"
        ));
        assert_ne!(changed, original);
        source.functions.get_mut(*id).unwrap()[0].body = changed;
        let red = reconcile(&source, INVENTORY).unwrap_err();
        assert!(red.contains("must stay borrowed"), "{red}");
        source.functions.get_mut(*id).unwrap()[0].body = original;
        reconcile(&source, INVENTORY).unwrap();
        println!("CONSUMER_BORROW_FALSIFIER {id}: RED {red}; GREEN Borrowed");
    }
    let id = "rum_stdlib::option_consumers::same_test::effective_same_test";
    let original = resolve::function(&source, id).unwrap().body.clone();
    let changed = original.replace(
        "let mut same_test = None;",
        "let mut same_test = None; let _copy = option_exprs.to_vec();",
    );
    assert_ne!(changed, original);
    source.functions.get_mut(id).unwrap()[0].body = changed;
    let red = reconcile(&source, INVENTORY).unwrap_err();
    assert!(red.contains("last borrowed RHS"), "{red}");
    source.functions.get_mut(id).unwrap()[0].body = original;
    reconcile(&source, INVENTORY).unwrap();
    println!("CONSUMER_SELECTOR_FALSIFIER RED {red}; GREEN Borrowed");
}

#[test]
fn unchanged_anchors_cannot_hide_changed_owners_bounds_or_observers() {
    let mut source = source::production().clone();
    for (path, old, new) in [
        (
            "rum-stdlib/src/option_consumers/same_test.rs",
            "SharedArgs::clone(self.rule)",
            "self.rule.to_vec().into()",
        ),
        (
            "rum-stdlib/src/predicates/collections/matrix.rs",
            "m.checked_mul(n)?",
            "n",
        ),
        (
            "rum-stdlib/src/predicates/collections/vm.rs",
            "s.admit_same_test_storage(storage, roots())?;",
            "",
        ),
        (
            "rum-stdlib/src/vm_cursors/options.rs",
            "if delayed && s.active_memory_limit().is_some()",
            "if false",
        ),
        (
            "rum-runtime/src/runtime/vm/resources/same_test.rs",
            "self.session.engine.debug.same_test_bytes = self.outer;",
            "",
        ),
        (
            "rum-runtime/src/runtime/accounting_mode/options/driver.rs",
            "state.adopt_charged(cx.session, value, incoming)?;",
            "state.adopt(cx.session, value)?;",
        ),
        (
            "rum-stdlib/src/strings/scripting/text_shape.rs",
            "options.separator = value.to_string();",
            "options.separator = value.to_string(); options.separator.push('x');",
        ),
        (
            "rum-stdlib/src/strings/scripting/url.rs",
            "Ok(Some(options))\n}",
            "drop(options); Ok(None)\n}",
        ),
        (
            "rum-runtime/src/runtime/accounting_mode/options.rs",
            "n.checked_add(expr_bytes(&value))",
            "Some(n)",
        ),
        (
            "rum-runtime/src/runtime/vm/resources.rs",
            "self.trace_roots(visitor);",
            "",
        ),
        (
            "rum-runtime/src/runtime/debug_tools/resources/memory/session.rs",
            ".saturating_add(order.prints.capacity() * size_of::<Deferred>())",
            "",
        ),
        (
            "rum-stdlib/src/tests/retained_option_consumers/live_source.rs",
            "assert_eq!(field.len(), source.len(),",
            "assert_eq!(field.len(), field.len(),",
        ),
    ] {
        let file = format!("crates/{path}");
        let original = source.files[&file].clone();
        let changed = original.replace(old, new);
        assert_ne!(changed, original, "{path}");
        source.files.insert(file.clone(), changed);
        let red = reconcile(&source, INVENTORY).unwrap_err();
        assert!(
            red.contains("stale consumer evidence") && red.contains(path),
            "{red}"
        );
        source.files.insert(file, original);
        reconcile(&source, INVENTORY).unwrap();
        println!("CONSUMER_SOURCE_FALSIFIER RED {red}; GREEN restored");
    }
}
