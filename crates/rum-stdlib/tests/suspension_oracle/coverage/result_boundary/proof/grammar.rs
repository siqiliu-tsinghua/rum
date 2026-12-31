//! Diagnostics for the restricted owners. This walk may only reject.
//! Acceptance always requires a complete positive production in sequence
//! or prepared, plus the resolved closure and both feature checks.
use super::source::Unit;
use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{
    Expr, Member, Pat, Stmt,
    visit::{self, Visit},
};

struct Screen<'a> {
    owner: &'a str,
    refusal: Option<&'static str>,
}

impl Screen<'_> {
    fn reject(&mut self, why: &'static str) {
        self.refusal.get_or_insert(why);
    }

    fn synchronous(&self, operand: &Expr) -> bool {
        let operand = operand.to_token_stream().to_string();
        match self.owner {
            "invoke" => {
                operand == quote!(iteration::start(s, name, args)).to_string()
                    || operand == quote!(folds::start(s, name, args, fallback)).to_string()
            }
            // Each driver admits exactly its own step edit: the VM drive's
            // plain route, and the saved drive's turn route plus the freeze
            // that hands the entry to the parked frame before the park.
            "Prepared::drive" => {
                operand == quote!(live.next(s, answer.take(), EditRoute::Vm)).to_string()
            }
            "Prepared::drive_saved_fold_list" => {
                operand == quote!(live.next(s, answer.take(), EditRoute::Saved(turn))).to_string()
                    || operand
                        == quote!(
                            s.freeze_retained_cursor::<Prepared, FeedbackAnswer>(turn, &cursor)
                        )
                        .to_string()
            }
            _ => false,
        }
    }

    /// The Q3 root-lending fix publishes the cursor's traced roots across the
    /// one synchronous guest evaluation in each driver. Only these two
    /// closures are permitted. The successor now uses a named constructor.
    fn lending(&self, closure: &syn::ExprClosure) -> bool {
        let closure = closure.to_token_stream().to_string();
        match self.owner {
            "Prepared::drive" | "Prepared::drive_saved_fold_list" => {
                closure == quote!(|s| s.evaluate(expr)).to_string()
            }
            _ => false,
        }
    }

    /// The retention-triage fix ends each nonfinal CompoundExpression result
    /// before the next guest evaluation. That one disposal, and nothing
    /// else, is part of the pinned production in the two sequence items.
    fn disposal(&self, call: &syn::ExprCall) -> bool {
        let call = call.to_token_stream().to_string();
        match self.owner {
            "AccountingContext<'_>::compound_from" => call == quote!(drop(value)).to_string(),
            "AccountedCompoundFrame::resume" => call == quote!(drop(outcome)).to_string(),
            _ => false,
        }
    }
}

impl<'ast> Visit<'ast> for Screen<'_> {
    fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
        if attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr") {
            self.reject("conditional owner");
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        match stmt {
            Stmt::Local(l) if matches!(l.pat, Pat::Wild(_)) => self.reject("discard"),
            Stmt::Item(_) => self.reject("local item or alias"),
            Stmt::Expr(Expr::MethodCall(m), Some(_)) if m.method == "evaluate" => {
                self.reject("unused wait")
            }
            _ => (),
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let path = &mac.path;
        let insert = self.owner == "AccountingContext<'_>::compound_from"
            && path.to_token_stream().to_string() == quote!(crate::resume_or_suspend).to_string();
        if !insert && !(self.owner == "invoke" && path.is_ident("matches")) {
            self.reject("opaque macro");
        }
        // The positive production fixes *all* tokens within either macro.
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if let Pat::TupleStruct(p) = &arm.pat {
            if p.path.is_ident("Err") && p.elems.iter().any(|e| matches!(e, Pat::Wild(_))) {
                self.reject("wildcard error");
            }
        }
        if matches!(arm.pat, Pat::Wild(_)) {
            self.reject("catch-all arm");
        }
        visit::visit_arm(self, arm);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        match expr {
            Expr::Try(t) if !self.synchronous(&t.expr) => self.reject("unproved ?"),
            Expr::Closure(c) if !self.lending(c) => self.reject("closure"),
            Expr::Field(f) if matches!(&f.member, Member::Named(id) if id=="handler") => {
                self.reject("saved pointer")
            }
            Expr::MethodCall(m) => match m.method.to_string().as_str() {
                "ok" | "err" | "map_err" | "into" | "unwrap" | "map" => {
                    self.reject("result conversion")
                }
                _ => (),
            },
            Expr::Call(c) => match &*c.func {
                Expr::Path(p) => match p.path.segments.last().unwrap().ident.to_string().as_str() {
                    "drop" if self.disposal(c) => (),
                    "drop" | "forget" => self.reject("discard"),
                    "catch_unwind" => self.reject("panic boundary"),
                    _ => (),
                },
                _ => self.reject("indirect call"),
            },
            _ => (),
        }
        visit::visit_expr(self, expr);
    }
}

impl Unit {
    pub(super) fn driver(
        &self,
        name: &str,
        allowed: TokenStream,
        rule: &str,
    ) -> Result<(), String> {
        let mut screen = Screen {
            owner: name,
            refusal: None,
        };
        screen.visit_item(&syn::parse_str(&self.named(name)?.text).unwrap());
        if let Some(reason) = screen.refusal {
            return Err(format!("{reason} in {name}"));
        }
        self.exact(name, allowed, rule)
    }
}
