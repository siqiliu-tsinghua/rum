//! The stock binding and the fresh invocation prove separate facts. These
//! changes keep the public ABI and the ordinary handler name intact.
use super::reject;

#[test]
fn only_the_private_initial_registration_can_supply_origin() {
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
                "session.mark_stock_extract(StockCore(()));",
                "",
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
                "if self.has_stock_extract()",
                "if true",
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
