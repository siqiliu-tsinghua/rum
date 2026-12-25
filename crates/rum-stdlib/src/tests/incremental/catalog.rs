//! Read every raw constructor, including inactive rows, before merging the
//! vocabulary shared between crates. Reject unrecognized declaration shapes.
use super::{BuiltinSpec, Growth, root};
use quote::ToTokens;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, Item, Lit};

#[derive(Clone, Debug)]
pub(super) struct Site {
    pub growth: Growth,
    pub hash: bool,
    pub dispatch: &'static str,
    pub handler: String,
    pub location: String,
}

pub(super) type Sites = BTreeMap<String, Site>;

fn hash_only(attrs: &[Attribute]) -> bool {
    if attrs.is_empty() {
        return false;
    }
    assert_eq!(attrs.len(), 1, "unexpected catalog attributes");
    assert_eq!(
        attrs[0].meta.to_token_stream().to_string(),
        r#"cfg (feature = "hash")"#,
        "unexpected catalog cfg"
    );
    true
}

fn path(expr: &Expr) -> String {
    let Expr::Path(p) = expr else {
        panic!("indirect catalog route: {}", expr.to_token_stream())
    };
    assert!(p.attrs.is_empty() && p.qself.is_none());
    p.path.to_token_stream().to_string().replace(' ', "")
}

fn constructor(file: &str, mut expr: &Expr, mut hash: bool, sites: &mut Sites) {
    while let Expr::MethodCall(method) = expr {
        assert!(
            matches!(
                method.method.to_string().as_str(),
                "protected" | "with_capability" | "with_messages"
            ),
            "unknown spec builder in {file}"
        );
        assert!(!hash || method.attrs.is_empty(), "nested cfg in {file}");
        hash |= hash_only(&method.attrs);
        expr = &method.receiver;
    }
    let Expr::Call(call) = expr else {
        panic!("hidden catalog branch in {file}")
    };
    assert!(!hash || call.attrs.is_empty(), "nested cfg in {file}");
    hash |= hash_only(&call.attrs);
    let Some(Expr::Lit(syn::ExprLit {
        lit: Lit::Str(name),
        ..
    })) = call.args.first()
    else {
        panic!("indirect catalog name in {file}")
    };
    let name = name.value();
    let dispatch = match path(&call.func).as_str() {
        "BuiltinSpec::new" | "BuiltinSpec::with_attributes" => "None",
        "BuiltinSpec::ordinary"
        | "BuiltinSpec::ordinary_with_attributes"
        | "BuiltinSpec::ordinary_with_hold" => "Ordinary",
        "BuiltinSpec::special"
        | "BuiltinSpec::special_with_attributes"
        | "BuiltinSpec::special_with_hold" => "SpecialForm",
        other => panic!("unknown spec constructor {other} for {name}"),
    };
    let mut args = call.args.iter().rev();
    let strategy = args.next().unwrap();
    let growth = match path(strategy).as_str() {
        "MemoryGrowthContract::NonAmplifying" => Growth::NonAmplifying,
        "MemoryGrowthContract::Preflight" => Growth::Preflight,
        "MemoryGrowthContract::Incremental" => Growth::Incremental,
        "MemoryGrowthContract::Delegated" => Growth::Delegated,
        other => panic!("unknown strategy {other} for {name}"),
    };
    let handler = if dispatch == "None" {
        "-".into()
    } else {
        path(args.next().unwrap())
    };
    let location = format!("{file}:{}", strategy.span().start().line);
    let site = Site {
        growth,
        hash,
        dispatch,
        handler,
        location,
    };
    assert!(
        sites.insert(name.clone(), site).is_none(),
        "duplicate raw definition for {name}"
    );
}

// Count explicit constructors even in unexpected containers or inactive
// items. An extra definition must not disappear behind the table parser.
#[derive(Default)]
struct Constructors(usize);

impl<'ast> Visit<'ast> for Constructors {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*call.func {
            if p.path.segments.iter().any(|s| s.ident == "BuiltinSpec") {
                self.0 += 1;
            }
        }
        visit::visit_expr_call(self, call);
    }
}

pub(super) fn read_file(file: &str, source: &str, sites: &mut Sites) {
    let syntax = syn::parse_file(source).unwrap();
    let mut constructors = Constructors::default();
    constructors.visit_file(&syntax);
    let before = sites.len();
    for item in syntax.items {
        let Item::Const(c) = item else { continue };
        if c.ty.to_token_stream().to_string() != "& [BuiltinSpec]" {
            continue;
        }
        let Expr::Reference(r) = *c.expr else {
            panic!("indirect catalog {file}")
        };
        let Expr::Array(a) = *r.expr else {
            panic!("indirect table {file}")
        };
        assert!(r.attrs.is_empty() && a.attrs.is_empty());
        for expr in &a.elems {
            constructor(file, expr, hash_only(&c.attrs), sites);
        }
    }
    assert_eq!(
        sites.len() - before,
        constructors.0,
        "unindexed constructor in {file}"
    );
}

fn read(dir: &Path, sites: &mut Sites) {
    for entry in fs::read_dir(dir).unwrap() {
        let file = entry.unwrap().path();
        if file.is_dir() {
            read(&file, sites);
        } else if file.extension().is_some_and(|s| s == "rs") {
            let source = fs::read_to_string(&file).unwrap();
            let file = file.strip_prefix(root()).unwrap().to_str().unwrap();
            read_file(file, &source, sites);
        }
    }
}

pub(super) fn sources() -> (Sites, Sites) {
    let mut core = Sites::new();
    let mut stdlib = Sites::new();
    read(
        &root().join("crates/rum-runtime/src/runtime/builtin_catalog"),
        &mut core,
    );
    read(&root().join("crates/rum-stdlib/src/catalog"), &mut stdlib);
    (core, stdlib)
}

fn compare(sites: &Sites, specs: &BTreeMap<&str, BuiltinSpec>) {
    let mut active = 0;
    for (name, site) in sites {
        if site.hash && !cfg!(feature = "hash") {
            assert!(
                !specs.contains_key(name.as_str()),
                "unexpected inactive {name}"
            );
            continue;
        }
        active += 1;
        let spec = &specs[name.as_str()];
        assert_eq!(
            site.growth, spec.memory_growth,
            "compiled strategy for {name}"
        );
        assert_eq!(
            site.dispatch,
            format!("{:?}", spec.dispatch),
            "compiled dispatch for {name}"
        );
        assert_eq!(
            site.handler == "-",
            spec.handler.is_none(),
            "handler for {name}"
        );
    }
    assert_eq!(
        specs.len(),
        active,
        "compiled entries outside the raw catalog"
    );
}

pub(super) fn check_source(
    core_specs: &BTreeMap<&str, BuiltinSpec>,
    stdlib_specs: &BTreeMap<&str, BuiltinSpec>,
    raw: &[(&str, Growth, &[&str])],
) {
    let (core, stdlib) = sources();
    assert_eq!((core.len(), stdlib.len()), (185, 476));
    compare(&core, core_specs);
    compare(&stdlib, stdlib_specs);
    let all = merge(core, stdlib);
    assert_eq!(all.len(), raw.len());
    for &(name, growth, attrs) in raw {
        let site = &all[name];
        assert_eq!(
            (site.growth, site.hash),
            (growth, !attrs.is_empty()),
            "raw strategy or cfg for {name}"
        );
    }
}

pub(super) fn merge(mut core: Sites, stdlib: Sites) -> Sites {
    let mut shared = vec![];
    for (name, site) in stdlib {
        if let Some(first) = core.insert(name.clone(), site) {
            assert_eq!((first.growth, first.hash), (Growth::NonAmplifying, false));
            assert_eq!(
                (core[&name].growth, core[&name].hash),
                (Growth::NonAmplifying, false)
            );
            shared.push(name);
        }
    }
    assert_eq!(
        shared,
        [
            "Alternatives",
            "Blank",
            "BlankNullSequence",
            "BlankSequence",
            "DigitCharacter",
            "EndOfLine",
            "EndOfString",
            "Except",
            "LetterCharacter",
            "Pattern",
            "PunctuationCharacter",
            "RegularExpression",
            "StartOfLine",
            "StartOfString",
            "StringExpression",
            "WhitespaceCharacter",
            "WordBoundary",
            "WordCharacter",
        ],
        "paired vocabulary drift"
    );
    core
}
