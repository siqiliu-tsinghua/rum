//! D3 evidence is independent of the C01/C02 body certificates. Reconcile the
//! complete set of consumers, then replay the assumptions behind each status.
mod proofs;
mod tests;

use std::collections::BTreeSet;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use super::model::{Site, Source, tokens};
use super::resolve;

const INVENTORY: &str = include_str!("inventory/consumer-obligations.tsv");
const BORROW: &str = "effective_same_test (option_exprs)";
const QUANTITY: &str = "borrow selected RHS through option re-entry, share traced original rule slots only on input suspension";

struct Consumer {
    id: &'static str,
    status: &'static str,
    functions: &'static [&'static str],
    expression: &'static str,
    quantity: &'static str,
    boundary: &'static str,
    declarations: &'static [&'static str],
}

const EXPECTED: &[Consumer] = &[
    Consumer {
        id: "D3-predicates-same-test",
        status: "Borrowed",
        functions: &[
            "rum_stdlib::predicates::collections::eval_duplicate_free_q_with_options",
            "rum_stdlib::predicates::collections::eval_list_containment_relation",
        ],
        expression: BORROW,
        quantity: QUANTITY,
        boundary: "duplicate scan and containment matrix, excludes guest call inputs and VM cursor",
        declarations: &[
            "DuplicateFreeQ",
            "ContainsAll",
            "ContainsAny",
            "ContainsExactly",
            "ContainsNone",
            "ContainsOnly",
            "DisjointQ",
            "IntersectingQ",
            "SubsetQ",
        ],
    },
    Consumer {
        id: "D3-sets-same-test",
        status: "Borrowed",
        functions: &[
            "rum_stdlib::structure_ops::ordering_sets::eval_union_with_options",
            "rum_stdlib::structure_ops::ordering_sets::eval_intersection_with_options",
            "rum_stdlib::structure_ops::ordering_sets::eval_complement_with_options",
        ],
        expression: BORROW,
        quantity: QUANTITY,
        boundary: "deduplication and set membership, excludes guest call inputs and VM cursor",
        declarations: &["Union", "Intersection", "Complement"],
    },
    Consumer {
        id: "D3-align-columns-separator",
        status: "LiveSourceP",
        functions: &["rum_stdlib::strings::scripting::text_shape::parse_align_columns_options"],
        expression: "value . to_string ()",
        quantity: "one separator buffer per live UTF-8 source occurrence including overlapping replacements",
        boundary: "separator_copy_is_bounded_by_live_input, excludes fixed default and output",
        declarations: &["AlignColumns"],
    },
    Consumer {
        id: "D3-url-parse-scheme",
        status: "LiveSourceP",
        functions: &["rum_stdlib::strings::scripting::url::parse_url_parse_options"],
        expression: "default_scheme . map (str :: to_owned)",
        quantity: "at most one buffer for the final validated live UTF-8 scheme, zero for None",
        boundary: "scheme_copy_is_bounded_by_live_input, excludes parsed output",
        declarations: &["UrlParse"],
    },
];

struct Sites<'a> {
    spelling: &'a str,
    file: &'a str,
    sites: Vec<Site>,
}

impl<'ast> Visit<'ast> for Sites<'_> {
    fn visit_expr_method_call(&mut self, expr: &'ast syn::ExprMethodCall) {
        if tokens(expr) == self.spelling {
            self.sites.push(Site::new(self.file, expr.span()));
        }
        visit::visit_expr_method_call(self, expr);
    }

    fn visit_expr_call(&mut self, expr: &'ast syn::ExprCall) {
        if tokens(expr) == self.spelling {
            self.sites.push(Site::new(self.file, expr.span()));
        }
        visit::visit_expr_call(self, expr);
    }
}

fn rows(inventory: &str) -> impl Iterator<Item = &str> {
    inventory
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

pub(super) fn reconcile(source: &Source, inventory: &str) -> Result<Vec<String>, String> {
    let mut seen = BTreeSet::new();
    let mut records = Vec::new();
    for line in rows(inventory) {
        let row: Vec<_> = line.split('\t').collect();
        if row.len() != 7 || row.iter().any(|field| field.is_empty()) {
            return Err("consumer obligation needs seven nonempty fields".into());
        }
        let expected = EXPECTED
            .iter()
            .find(|expected| expected.id == row[0])
            .ok_or("unknown consumer obligation")?;
        if !seen.insert(row[0]) {
            return Err("duplicate consumer obligation".into());
        }
        if row[1] != expected.status
            || row[2] != expected.functions.join(",")
            || row[4] != expected.expression
            || row[5] != expected.quantity
            || row[6] != expected.boundary
        {
            return Err(format!(
                "consumer obligation changed or claimed covered: {}",
                row[0]
            ));
        }
        let mut anchors = Vec::new();
        let mut spans = Vec::new();
        for id in expected.functions {
            let function = resolve::function(source, id)?;
            let mut found = Sites {
                spelling: expected.expression,
                file: &function.site.file,
                sites: Vec::new(),
            };
            found.visit_block(&function.body());
            let [site] = found.sites.as_slice() else {
                return Err(format!("consumer expression missing or ambiguous: {id}"));
            };
            anchors.push(format!("{}:{}", site.file, site.start.0));
            spans.push(site.display());
        }
        if row[3] != anchors.join(",") {
            return Err(format!("consumer source anchor drifted: {}", row[0]));
        }
        records.push(format!("CONSUMER_EVIDENCE\t{line}\t{}", spans.join(",")));
    }
    if seen != EXPECTED.iter().map(|expected| expected.id).collect() {
        return Err("consumer obligation removed".into());
    }
    proofs::verify(source)?;
    Ok(records)
}

// The underlying merge obligations remain N/Pending. Each link identifies the
// distinct consumer decision without promoting the declaration or its callers.
pub(super) fn links(obligations: &str) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for line in rows(obligations) {
        let row: Vec<_> = line.split('\t').collect();
        if row.len() != 8 {
            return Err("malformed obligation".into());
        }
        if let Some(expected) = EXPECTED.iter().find(|e| e.declarations.contains(&row[1])) {
            let evidence = format!(
                "crates/rum-runtime/src/runtime/options/core.rs:119-125,231-243 + crates/rum-runtime/src/runtime/accounting_mode/options/driver.rs:14-81,108-128 + consumer-obligations.tsv#{}",
                expected.id
            );
            if row[0] != format!("N:{}", row[1])
                || row[2..4] != ["N", "Pending"]
                || row[6] != evidence
                || !seen.insert(row[1])
            {
                return Err(format!("stale consumer link: {}", row[1]));
            }
        } else if row[6].contains("consumer-obligations.tsv") {
            return Err(format!("unexpected consumer link: {}", row[1]));
        }
    }
    if seen.len() != EXPECTED.iter().map(|e| e.declarations.len()).sum::<usize>() {
        return Err("missing consumer link".into());
    }
    Ok(())
}

pub(super) fn verify(source: &Source) {
    for record in reconcile(source, INVENTORY).expect("four independently justified D3 consumers") {
        println!("{record}");
    }
    links(include_str!("inventory/obligations.tsv")).unwrap();
    assert_eq!(
        reconcile(source, "").unwrap_err(),
        "consumer obligation removed"
    );
    for expected in EXPECTED {
        let Consumer { id, status, .. } = expected;
        let bad = INVENTORY.replace(&format!("{id}\t{status}"), &format!("{id}\tCovered"));
        assert_ne!(bad, INVENTORY);
        let red = reconcile(source, &bad).unwrap_err();
        assert!(red.contains("claimed covered"));
        reconcile(source, INVENTORY).unwrap();
        println!("CONSUMER_FALSIFIER {id}: RED {red}; GREEN {status}");
    }
}
