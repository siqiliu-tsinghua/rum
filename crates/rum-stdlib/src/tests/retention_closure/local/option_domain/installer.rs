//! Check the three concrete installer declarations. The VM binder must call
//! the supplied function once on the same session before binding the catalog.
use super::*;

const CORE: &str = "rum_stdlib::install_core";
const SPECS: &str = "rum_stdlib::install_specs";
const BINDER: &str = "rum_runtime::runtime::model::session::Session::bind_core_vm_builtins";
pub(in super::super) const BINDER_FILE: &str = "crates/rum-runtime/src/runtime/vm/mod.rs";

#[derive(Default)]
struct Installs(usize);

impl Installs {
    fn record(&mut self, ident: &syn::Ident) {
        if [
            "bind_core_vm_builtins",
            "install_option_reentry_domain",
            "register_option_reentry",
        ]
        .iter()
        .any(|name| ident == *name)
        {
            self.0 += 1;
        }
    }
}

impl<'a> Visit<'a> for Installs {
    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        self.record(&call.method);
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_path(&mut self, expr: &'a syn::ExprPath) {
        if let Some(segment) = expr.path.segments.last() {
            self.record(&segment.ident);
        }
        visit::visit_expr_path(self, expr);
    }
}

pub(super) fn verify(source: &Source) -> Result<(), String> {
    for (id, sig, first) in [
        (
            CORE,
            "fn install_core(session: &mut Session)",
            "session.bind_core_vm_builtins(install_specs);",
        ),
        (
            SPECS,
            "fn install_specs(session: &mut Session)",
            "session.install_option_reentry_domain(option_domain::DECLARATION);",
        ),
    ] {
        let f = resolve::function(source, id)?;
        let body = f.body();
        let mut calls = Installs::default();
        calls.visit_block(&body);
        if f.site.file != "crates/rum-stdlib/src/lib.rs"
            || tokens(&f.sig()) != signature(sig)
            || body.stmts.first().map(tokens) != Some(tokens(&ast::<syn::Stmt>(first)))
            || calls.0 != 1
        {
            return Err(format!(
                "installer must consume the one domain declaration via {id}"
            ));
        }
    }
    let binder = resolve::function(source, BINDER)?;
    if binder.site.file != BINDER_FILE
        || tokens(&binder.sig())
            != signature("fn bind_core_vm_builtins(&mut self, install: fn(&mut Self))")
        || tokens(&binder.body())
            != block(
                "{ let since = self.engine.generation(); install(self); self.bind_vm_catalog(since); }",
            )
    {
        return Err("installer must pass the same session through the VM binder once".into());
    }
    Ok(())
}

#[test]
fn installer_rejects_redirected_or_extra_domain_writes() {
    let source = source::production();
    verify(source).unwrap();
    for (id, body) in [
        (CORE, "{ session.bind_core_vm_builtins(other); }"),
        (
            BINDER,
            "{ let since = self.engine.generation(); self.bind_vm_catalog(since); }",
        ),
        (SPECS, "{ session.install_option_reentry_domain(&[]); }"),
        (
            SPECS,
            "{ session.install_option_reentry_domain(option_domain::DECLARATION); session.register_option_reentry::<Other>(); }",
        ),
        (
            CORE,
            "{ session.bind_core_vm_builtins(install_specs); Session::install_option_reentry_domain(session, &[]); }",
        ),
    ] {
        let mut changed = source.clone();
        changed.functions.get_mut(id).unwrap()[0].body = block(body);
        assert!(verify(&changed).unwrap_err().contains("installer"), "{id}");
    }
}
