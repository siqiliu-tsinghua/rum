//! Replace the domain once before either attested installation. The fresh
//! branch starts its attestation after the runtime installed the kernel.
use super::*;

const CORE: &str = "rum_stdlib::install_core";
const SPECS: &str = "rum_stdlib::install_specs";
const BINDER: &str = "rum_runtime::runtime::model::session::Session::bind_core_vm_builtins";
pub(in super::super) const BINDER_FILE: &str = "crates/rum-runtime/src/runtime/vm/mod.rs";

const DOMAIN: &str = "session.install_option_reentry_domain(option_domain::DECLARATION);";
const SPLIT: &str = "
    if session.prepare_standard_core() {
        session.bind_core_vm_builtins(install_specs);
    } else {
        session.bind_core_vm_builtins(|session| {
            for spec in core_builtin_specs() {
                session.register_builtin(*spec);
            }
            install_specs(session);
        });
    }";

#[derive(Default)]
struct Installs(usize);

impl Installs {
    fn record(&mut self, ident: &syn::Ident) {
        if [
            "bind_core_vm_builtins",
            "install_option_reentry_domain",
            "register_option_reentry",
            "prepare_standard_core",
            "core_builtin_specs",
            "install_specs",
            "install_core",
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
    for (id, sig, prefix) in [
        (
            CORE,
            "fn install_core(session: &mut Session)",
            &[DOMAIN, SPLIT][..],
        ),
        (
            SPECS,
            "fn install_specs(session: &mut Session)",
            &["for spec in catalog::ARITHMETIC_BUILTINS { session.register_builtin(*spec); }"][..],
        ),
    ] {
        let f = resolve::function(source, id)?;
        let body = f.body();
        let mut calls = Installs::default();
        for stmt in body.stmts.iter().skip(prefix.len()) {
            calls.visit_stmt(stmt);
        }
        if f.site.file != "crates/rum-stdlib/src/lib.rs"
            || tokens(&f.sig()) != signature(sig)
            || !body
                .stmts
                .iter()
                .take(prefix.len())
                .map(tokens)
                .eq(prefix.iter().map(|s| tokens(&ast::<syn::Stmt>(s))))
            || calls.0 != 0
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
    for prefix in [
        SPLIT.to_owned(),
        format!("{DOMAIN} {DOMAIN} {SPLIT}"),
        format!("{SPLIT} {DOMAIN}"),
        format!("{} {SPLIT}", DOMAIN.replace("session.", "other.")),
        format!(
            "{DOMAIN} {}",
            SPLIT.replace("session.prepare", "other.prepare")
        ),
        format!("{DOMAIN} {}", SPLIT.replace("session.bind", "other.bind")),
        format!("{DOMAIN} {}", SPLIT.replace("install_specs(session);", "")),
        format!("{DOMAIN} {SPLIT} install_specs(session);"),
    ] {
        let mut changed = source.clone();
        changed.functions.get_mut(CORE).unwrap()[0].body = block(&format!("{{ {prefix} }}"));
        assert!(
            verify(&changed).unwrap_err().contains("installer"),
            "{prefix}"
        );
    }
    for (id, body) in [
        (CORE, "{ session.bind_core_vm_builtins(other); }"),
        (
            BINDER,
            "{ let since = self.engine.generation(); self.bind_vm_catalog(since); }",
        ),
        (SPECS, "{ session.install_option_reentry_domain(&[]); }"),
        (
            SPECS,
            "{ for spec in catalog::ARITHMETIC_BUILTINS { session.register_builtin(*spec); }
            for spec in core_builtin_specs() { session.register_builtin(*spec); } }",
        ),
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
