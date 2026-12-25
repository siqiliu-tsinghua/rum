//! Check the readable source anchor and bind its name and finding to the
//! enclosing function or dispatch item. Pins are drift alarms, never construction proofs.
use super::root;
use quote::ToTokens;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path};
use syn::spanned::Spanned;
use syn::visit::Visit;

#[derive(Default)]
pub(super) struct Sources(BTreeMap<String, (String, syn::File)>);

struct Enclosing<'a> {
    function: &'a str,
    line: usize,
    tokens: Option<String>,
}

impl Enclosing<'_> {
    fn consider(&mut self, ident: &syn::Ident, item: &impl ToTokens) {
        let span = item.span();
        if ident == self.function && (span.start().line..=span.end().line).contains(&self.line) {
            assert!(self.tokens.is_none(), "ambiguous evidence for {ident}");
            self.tokens = Some(item.to_token_stream().to_string());
        }
    }
}

impl<'ast> Visit<'ast> for Enclosing<'_> {
    // The two guarded string handlers are emitted by a macro and then
    // re-exported. Check the definition, both invocations and the import.
    fn visit_item_macro(&mut self, item: &'ast syn::ItemMacro) {
        if let Some(ident) = item.ident.as_ref().or_else(|| item.mac.path.get_ident()) {
            self.consider(ident, item);
        }
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        if let syn::UseTree::Path(path) = &item.tree {
            self.consider(&path.ident, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.consider(&item.sig.ident, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.consider(&item.sig.ident, item);
    }
}

impl Sources {
    pub fn insert(&mut self, file: &str, source: String) {
        let ast = syn::parse_file(&source).unwrap();
        self.0.insert(file.to_owned(), (source, ast));
    }

    // Bind the reviewed source and label together, so that two otherwise
    // valid sites (or two equal-size disposition cohorts) cannot be swapped.
    pub fn pin(&mut self, label: &str, site: &str, function: &str, anchor: Option<&str>) -> String {
        let (file, number) = site.rsplit_once(':').unwrap();
        assert!(
            file.starts_with("crates/rum-stdlib/src/")
                || file.starts_with("crates/rum-runtime/src/")
        );
        assert!(
            Path::new(file)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        );
        assert!(!file.contains("/tests/") && file.ends_with(".rs"));
        if !self.0.contains_key(file) {
            let source = fs::read_to_string(root().join(file))
                .unwrap_or_else(|_| panic!("missing evidence file for {label}: {file}"));
            self.insert(file, source);
        }
        let (source, ast) = &self.0[file];
        let line = number.parse::<usize>().unwrap();
        if let Some(anchor) = anchor {
            assert!(!anchor.trim().is_empty(), "empty evidence for {label}");
            let actual = source
                .lines()
                .nth(line.checked_sub(1).unwrap())
                .map(str::trim);
            assert_eq!(actual, Some(anchor), "stale evidence for {label} at {site}");
        }
        let mut witness = Enclosing {
            function,
            line,
            tokens: None,
        };
        witness.visit_file(ast);
        let tokens = witness
            .tokens
            .unwrap_or_else(|| panic!("wrong evidence function for {label} at {site}: {function}"));
        let input = format!(
            "{label}\n{site}\n{function}\n{}\n{tokens}",
            anchor.unwrap_or("")
        );
        format!("{:x}", Sha256::digest(input))[..16].to_owned()
    }
}
