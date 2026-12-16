//! Independent promotion baseline, installed obligations, and rejected frontier.

use std::collections::{BTreeMap, BTreeSet};

use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use super::model::*;
use super::{effects, leaves, methods, resolve, typed_resume_macro, types};

pub(super) const DEMO: &str = "fixture::accepted::root";
pub(super) const SESSION: &str = "rum_runtime::runtime::model::session::Session";

pub(super) fn proposed_boundaries(source: &Source) {
    for line in include_str!("inventory/proposed-boundaries.tsv")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 8);
        assert!(fields.iter().all(|f| !f.is_empty()));
        assert_eq!(fields[1], "ProposedPending");
        let anchor = resolve::function(source, fields[2]).expect("live boundary anchor");
        println!("PROPOSED_BOUNDARY\t{line}\t{}", anchor.site.display());
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Region {
    pub witness: String,
    pub root: Id,
    pub covered: bool,
    pub entry: Vec<Ty>,
    pub exit: Ty,
}

pub(super) fn baseline() -> Vec<Region> {
    vec![Region {
        witness: "demo".into(),
        root: DEMO.into(),
        covered: true,
        entry: vec![Ty::Scalar("usize".into())],
        exit: Ty::Outgoing(format!("{}::Outgoing", leaves::PREFIX)),
    }]
}

pub(super) fn verify(
    source: &Source,
    records: &[Region],
    promoted: &[Region],
    leaves: &[leaves::Leaf],
) -> Result<Proof, String> {
    for expected in promoted {
        let Some(actual) = records.iter().find(|r| r.witness == expected.witness) else {
            return Err(format!("coverage record removed: {}", expected.witness));
        };
        if actual != expected {
            return Err(format!(
                "promotion changed or downgraded: {}",
                expected.witness
            ));
        }
    }
    let mut proof = Proof::default();
    for region in records.iter().filter(|r| r.covered) {
        let f = resolve::function(source, &region.root)?;
        let marker = format!("retention-region:{}", region.witness);
        let marked: Vec<_> = source
            .functions
            .values()
            .flatten()
            .filter(|f| {
                f.attrs()
                    .iter()
                    .any(|a| a.path().is_ident("doc") && tokens(&a.meta).contains(&marker))
            })
            .map(|f| f.id.clone())
            .collect();
        if marked != [region.root.clone()] {
            return Err(format!(
                "root marker missing or redirected: {}",
                region.witness
            ));
        }
        proof = effects::check(source, &region.root, leaves).map_err(|e| e.to_string())?;
        let entry: Vec<_> = types::signature(source, f)?
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        if entry != region.entry || types::output(source, f)? != region.exit {
            return Err(format!("entry/exit contract changed: {}", region.witness));
        }
    }
    Ok(proof)
}

#[derive(Default)]
pub(super) struct Frontier {
    pub bodies: BTreeSet<Id>,
    pub rejected: BTreeSet<Diagnostic>,
    pub resolved: BTreeSet<ResolvedEdge>,
    pub constructors: BTreeSet<ResolvedEdge>,
    pub methods: BTreeMap<Site, methods::Selection>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct ResolvedEdge {
    pub definition: Id,
    pub site: Site,
    pub target: Id,
}

// One indexed body, including a conditional alternative. This enumerates the
// existing visitor's claims; it does not certify the body or follow callees.
pub(super) fn definition_edges(source: &Source, f: &Function) -> Frontier {
    let mut report = Frontier::default();
    Edges {
        source,
        function: f,
        witness: vec![f.id.clone()],
        report: &mut report,
        pending: &mut Vec::new(),
        locals: parameter_names(f),
        methods: methods::claims(source, f),
    }
    .visit_block(&f.body());
    report
}

// Keep both original public option roots. The former fixed-point entry had
// direct edges to cache, tracing, accounting and timing. The VM reaches these
// through its instruction and receiver dispatch instead. Treat every surviving
// side of the cut and every new return boundary as a root, even when a trait
// call or method is rejected by the diagnostic traversal.
pub(super) fn option_routes(source: &Source, roots: &[Id]) -> Frontier {
    let mut origins = roots.to_vec();
    for method in [
        "cached_expr_is_evaluation_stable",
        "push_evaluation_pass_trace",
        "refresh_monitor_scope_display",
        "emit_monitor_display",
        "abandon_pending_suspension",
        "ensure_accounting_shadow",
        "resume_vm_with_input",
        "resume_vm_slots",
        "wake_vm_slots",
        "wake_receivers",
        "deliver_slot",
        "evaluate_for_receiver",
        "park_vm_caller_suffix",
        "disarm_panicked_vm",
        "insert_vm_boundary",
        "vm_begin_package",
        "resume_call_with_dispatch_plan",
    ] {
        origins.push(format!("{SESSION}::{method}"));
    }
    for path in [
        "profiling::timing::record_profile_runtime_path_timing_adopted",
        "profiling::timing::runtime_path_timing_start",
        "profiling::timing::runtime_path_timing_start_adopted",
        "profiling::timing::record_profile_runtime_path_timing_adopted_defer_pause",
        "resolution::should_track_evaluation_cycle",
        "suspension::typed::witness::slot_witness",
        "vm::machine::Machine::queue_segment",
        "vm::machine::Machine::retire_child",
        "vm::boundary::Parked::wake",
        "vm::boundary::Parked::abandon",
        "vm::boundary::Parked::output_boundary",
        "vm::cycles::Active::enter",
        "vm::cycles::Active::insert",
        "vm::cycles::Active::leave",
    ] {
        origins.push(format!("rum_runtime::runtime::{path}"));
    }
    for method in ["invoke", "Prepared::drive", "Prepared::next"] {
        origins.push(format!(
            "rum_stdlib::functional_ops::feedback::prepared::{method}"
        ));
    }
    frontier(source, &origins)
}

// Diagnostic enumeration only. It cannot return a coverage certificate and
// never treats visiting children of a rejected parent as admitting that parent.
pub(super) fn frontier(source: &Source, roots: &[Id]) -> Frontier {
    let mut report = Frontier::default();
    let mut pending: Vec<_> = roots
        .iter()
        .map(|id| {
            (
                resolve::function(source, id)
                    .unwrap_or_else(|error| panic!("exact frontier root {id}: {error}"))
                    .clone(),
                vec![id.clone()],
            )
        })
        .collect();
    let mut seen = BTreeSet::new();
    while let Some((f, witness)) = pending.pop() {
        if !seen.insert(methods::key(&f)) {
            continue;
        }
        report.bodies.insert(f.id.clone());
        Edges {
            source,
            function: &f,
            witness,
            report: &mut report,
            pending: &mut pending,
            locals: parameter_names(&f),
            methods: methods::claims(source, &f),
        }
        .visit_block(&f.body());
    }
    report
}

struct Edges<'a> {
    source: &'a Source,
    function: &'a Function,
    witness: Vec<Id>,
    report: &'a mut Frontier,
    pending: &'a mut Vec<(Function, Vec<Id>)>,
    methods: BTreeMap<Site, Result<methods::Selection, String>>,
    locals: BTreeSet<String>,
}

impl Edges<'_> {
    fn reject(
        &mut self,
        span: proc_macro2::Span,
        kind: Kind,
        target: Option<Id>,
        reason: impl Into<String>,
    ) {
        self.report.rejected.insert(Diagnostic {
            kind,
            site: Site::new(&self.function.site.file, span),
            target,
            witness: self.witness.clone(),
            reason: reason.into(),
        });
    }
}

impl<'ast> Visit<'ast> for Edges<'_> {
    fn visit_pat_ident(&mut self, pat: &'ast syn::PatIdent) {
        self.locals.insert(pat.ident.to_string());
        visit::visit_pat_ident(self, pat);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        let result = if let syn::Expr::Path(path) = &*call.func {
            if path.qself.is_some()
                || path
                    .path
                    .get_ident()
                    .is_some_and(|p| self.locals.contains(&p.to_string()))
            {
                Err("trait projection or runtime callable local".into())
            } else {
                resolve::path(self.source, &self.function.module, &path.path)
            }
        } else {
            Err("runtime callable expression".into())
        };
        match result {
            // Constructor identity is known; payload effects are still visited
            // below and effects::check alone can certify ownership.
            Ok(target) if resolve::standard_variant(&target).is_some_and(|(_, v)| v != "None") => {
                self.report.constructors.insert(ResolvedEdge {
                    definition: self.function.id.clone(),
                    site: Site::new(&self.function.site.file, call.span()),
                    target,
                });
            }
            Ok(target) => match resolve::function(self.source, &target) {
                Ok(_) => {
                    self.report.resolved.insert(ResolvedEdge {
                        definition: self.function.id.clone(),
                        site: Site::new(&self.function.site.file, call.span()),
                        target: target.clone(),
                    });
                    let mut witness = self.witness.clone();
                    witness.push(target.clone());
                    self.pending.push((
                        resolve::function(self.source, &target).unwrap().clone(),
                        witness,
                    ));
                }
                Err(reason) => self.reject(
                    call.span(),
                    if target.starts_with("std::vec::Vec::") {
                        Kind::RET001
                    } else {
                        Kind::RET002
                    },
                    Some(target),
                    reason,
                ),
            },
            Err(reason) => self.reject(call.span(), Kind::RET002, None, reason),
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let site = Site::new(&self.function.site.file, call.span());
        match self
            .methods
            .remove(&site)
            .unwrap_or_else(|| Err("method outside checked lexical scope".into()))
        {
            Ok(selection) => {
                let target = selection.function.id.clone();
                self.report.resolved.insert(ResolvedEdge {
                    definition: self.function.id.clone(),
                    site: site.clone(),
                    target: target.clone(),
                });
                let mut witness = self.witness.clone();
                witness.push(target);
                self.pending.push((selection.function.clone(), witness));
                self.report.methods.insert(site, selection);
            }
            Err(reason) => {
                let target = if matches!(&*call.receiver, syn::Expr::Path(p) if p.path.is_ident("self"))
                {
                    self.function
                        .owner
                        .as_ref()
                        .map(|owner| format!("{owner}::{}", call.method))
                        .filter(|id| resolve::function(self.source, id).is_ok())
                } else {
                    None
                };
                self.reject(
                    call.span(),
                    Kind::RET002,
                    target,
                    format!("method syntax: {reason}"),
                );
            }
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if let Some(arm) = typed_resume_macro::checked(self.source, self.function, mac) {
            // Recognizing syntax earns no ownership coverage. These fixed
            // expansion operations remain rejected at the invocation span;
            // argument expressions retain their own spans and normal visitor.
            for reason in arm.expansion_rejections() {
                self.reject(mac.span(), Kind::RET002, None, reason);
            }
            self.visit_expr(&arm.result);
            let enclosing_locals = self.locals.clone();
            self.visit_pat(&arm.value);
            self.visit_expr(&arm.success);
            self.locals = enclosing_locals;
            self.visit_expr(&arm.session);
            self.visit_expr(&arm.frame);
            return;
        }
        self.reject(
            mac.span(),
            Kind::RET003,
            None,
            "unexpanded macro; contents are not resolved Rust",
        );
    }

    fn visit_expr(&mut self, expr: &'ast syn::Expr) {
        let reason = match expr {
            syn::Expr::ForLoop(_) => Some("implicit IntoIterator/next/iterator Drop not modeled"),
            syn::Expr::Try(_) => Some("implicit Try/FromResidual/error ownership not modeled"),
            syn::Expr::Index(_) => {
                Some("implicit Index/Deref/bounds exceptional effects not proved")
            }
            syn::Expr::Binary(_) | syn::Expr::Unary(_) | syn::Expr::Cast(_) => {
                Some("primitive operand proof or exact operator/conversion impl required")
            }
            syn::Expr::Closure(_) => {
                self.reject(expr.span(), Kind::RET002, None, "closure capture/callback effects unresolved; closure body is a rejected boundary");
                return;
            }
            _ => None,
        };
        if let Some(reason) = reason {
            self.reject(expr.span(), Kind::RET002, None, reason);
        }
        visit::visit_expr(self, expr);
    }
}

fn parameter_names(f: &Function) -> BTreeSet<String> {
    struct Names(BTreeSet<String>);
    impl<'ast> Visit<'ast> for Names {
        fn visit_pat_ident(&mut self, pat: &'ast syn::PatIdent) {
            self.0.insert(pat.ident.to_string());
        }
    }
    let mut names = Names(BTreeSet::new());
    for arg in &f.sig().inputs {
        match arg {
            syn::FnArg::Typed(arg) => names.visit_pat(&arg.pat),
            syn::FnArg::Receiver(_) => {
                names.0.insert("self".into());
            }
        }
    }
    names.0
}
