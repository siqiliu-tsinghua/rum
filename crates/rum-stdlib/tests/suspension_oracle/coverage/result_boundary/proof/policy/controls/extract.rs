//! The stock binding and the fresh invocation prove separate facts. These
//! changes keep the public ABI and the ordinary handler name intact.
use super::{read, reject};

#[test]
fn each_request_driver_records_admission_after_ticket_promotion() {
    for (file, drivers) in [
        (
            "R/session/session_requests/eval.rs",
            ["eval_request_admitted", "eval_expr_request_admitted"],
        ),
        (
            "R/session/session_requests/batch.rs",
            ["eval_script_request_admitted", "eval_file_request_admitted"],
        ),
    ] {
        let legal = read(file);
        let store = "self.request_admitted = true;";
        assert_eq!(legal.matches(store).count(), drivers.len());
        for driver in drivers {
            let start = legal.find(&format!("fn {driver}(")).unwrap();
            let (before, _) = legal[start..].split_once(store).unwrap();
            assert!(before.trim_end().ends_with(
                "self.reject_overlapping_evaluation_request()?;\n        \
                 let promoted = self.activate_pending_accepted_request()?;"
            ));
            let site = format!("{before}{store}");
            reject("Publish", file, &[(driver, &site, before)]);
        }
    }
}

#[test]
fn only_the_private_kernel_loop_can_supply_origin() {
    reject(
        "Install",
        "R/session/session_state.rs",
        &[
            (
                "forgeable stock token",
                "struct StockCore(());",
                "struct StockCore(pub(in crate::runtime) ());",
            ),
            (
                "missing stock mark",
                "self.mark_stock_extract(StockCore(()));",
                "",
            ),
            (
                "second domain",
                "route.option_domain_generation != 1",
                "false",
            ),
            ("skip user state", "|| !self.fresh_standard_state()", ""),
            (
                "admitted at construction",
                "request_admitted: false,",
                "request_admitted: true,",
            ),
            ("no admission veto", "!self.request_admitted", "true"),
            (
                "no ticket veto",
                "self.next_request_generation.get() == 1",
                "true",
            ),
            (
                "dirty epoch",
                "self.evaluation_epoch != self.builtins.len() as u64",
                "false",
            ),
            (
                "reuse caller catalog",
                "&& self.vm_stock_core_untouched()",
                "",
            ),
            (
                "skip vacant stamp",
                "if !self.vm_bindings_vacant()",
                "if false",
            ),
            (
                "open private loop",
                "fn install_stock_core(",
                "pub fn install_stock_core(",
            ),
        ],
    );
    reject(
        "Grant",
        "R/vm/routes.rs",
        &[
            (
                "mark on write",
                "stock_extract: false,",
                "stock_extract: true,",
            ),
            (
                "reattest origin",
                "slot.stock_extract = false;",
                "slot.stock_extract = true;",
            ),
            (
                "generation grants origin",
                "self.engine.debug.bindings.slots[EXTRACT_SLOT].stock_extract\n",
                "self.engine.debug.bindings.slots[EXTRACT_SLOT].generation != 0\n",
            ),
            (
                "interned id alone grants",
                "== slot.id && slot.stock_extract",
                "== slot.id",
            ),
            (
                "no mismatch veto",
                "symbol.interned_id() == slot.id && ",
                "",
            ),
            (
                "stale stock stamp",
                "generation == self.engine.generation()",
                "generation != 0",
            ),
        ],
    );
    reject(
        "Grant",
        "R/vm/routes/registrations.rs",
        &[(
            "replay preserves origin",
            "stage.clear_stock_extract();",
            "",
        )],
    );
    reject(
        "Grant",
        "R/session/binary_snapshot/mod.rs",
        &[("import preserves origin", "self.clear_stock_extract();", "")],
    );
}

#[test]
fn generic_entry_cannot_mint_or_inherit_a_fresh_build() {
    reject(
        "Dispatch",
        "R/vm/guest/build.rs",
        &[
            (
                "crate-visible Build field",
                "struct BuildProof(());",
                "struct BuildProof(pub(in crate::runtime) ());",
            ),
            (
                "Part fabricated proof",
                r#"handler, "Part", growth, None"#,
                r#"handler, "Part", growth, Some(BuildProof(()))"#,
            ),
            ("lost proof", "Some(BuildProof(())),", "None,"),
        ],
    );
    reject(
        "Dispatch",
        "R/vm/profile/ranges.rs",
        &[
            (
                "profile lost fresh proof",
                "self.profile_admitted_leaf(handler, name, args, Some(proof))",
                "self.profile_leaf(handler, name, args)",
            ),
            (
                "profile reused entry",
                "None => self.invoke_vm_body(handler, name, args),",
                "None => self.invoke_vm_handler(handler, name, args),",
            ),
        ],
    );
    reject(
        "Grant",
        "R/vm/dispatch.rs",
        &[
            (
                "generic fallback for Build",
                "return self.run_accounting_build(handler, head, args, proof);",
                "return self.run_accounting_builtin(handler, head, args);",
            ),
            (
                "dropped handler proof",
                "self.run_build_handler(handler, &Expr::Atom(Atom::Symbol(name)), args, proof)",
                "self.invoke_vm_body(handler, name, args)",
            ),
        ],
    );
    reject(
        "Arm",
        "R/accounting_mode/mod.rs",
        &[
            (
                "grant without origin",
                "self.matches_stock_extract(name)",
                "true",
            ),
            ("grant with identity", "&& name.identity().is_none()", ""),
            (
                "grant without catalog",
                "&& self.vm_catalog_builtin_is_canonical(*name)",
                "",
            ),
            ("grant by spelling", "&& name.is_system()", ""),
            (
                "ignore companion",
                "symbol.and_then(|s| self.accounting_adapter(s))",
                "None",
            ),
        ],
    );
}
