//! Index the *whole* syntax item that owns a compiler location. A closure,
//! operator, local helper or derive belongs to its enclosing item. Keep the
//! impl header (including associated types) and lexical imports as well.
use super::workspace;
use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs};
use syn::{ImplItem, Item, spanned::Spanned};

pub(super) const RT: &str = "crates/rum-runtime/src/runtime/";
pub(super) const LIB: &str = "crates/rum-stdlib/src/";
const BRIDGE: &str = "crates/rum-snapshot/src/";
const CORE: &str = "crates/rum-core/src/";

pub(super) fn short(file: &str) -> String {
    for (root, prefix) in [(RT, "R/"), (LIB, "S/"), (CORE, "C/"), (BRIDGE, "B/")] {
        if let Some(file) = file.strip_prefix(root) {
            return format!("{prefix}{file}");
        }
    }
    panic!("unrecognized compiler source {file}")
}

pub(super) fn read(file: &str) -> String {
    let (prefix, rest) = file.split_once('/').unwrap();
    let root = match prefix {
        "B" => BRIDGE,
        "C" => CORE,
        "D" => "crates/rum-derive/src/",
        "R" => RT,
        "S" => LIB,
        _ => panic!("unknown project path {file}"),
    };
    fs::read_to_string(workspace().join(root).join(rest)).unwrap()
}

pub(super) fn digest(text: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(text.as_ref()))
}

pub(super) struct Body {
    pub name: String,
    pub text: String,
    pub header: String,
    first: usize,
    last: usize,
}

impl Body {
    fn new(name: String, item: &impl ToTokens, header: &str) -> Self {
        let span = item.span();
        Self {
            name,
            text: item.to_token_stream().to_string(),
            header: header.into(),
            first: span.start().line,
            last: span.end().line,
        }
    }

    pub fn covers(&self, line: usize) -> bool {
        (self.first..=self.last).contains(&line)
    }

    pub fn fingerprint(&self) -> String {
        digest(format!("{}\n{}", self.header, self.text))
    }
}

pub(super) struct Unit {
    pub scope: String,
    pub complete: String,
    pub bodies: Vec<Body>,
    pub implementations: Vec<String>,
}

impl Unit {
    pub fn parse(text: &str) -> Self {
        let tree = syn::parse_file(text).unwrap();
        let mut bodies = Vec::new();
        let mut implementations = Vec::new();
        let attrs = &tree.attrs;
        let mut scope = quote!(#(#attrs)*);
        for item in &tree.items {
            let name = match item {
                Item::Fn(f) => &f.sig.ident,
                Item::Struct(s) => &s.ident,
                Item::Enum(e) => &e.ident,
                Item::Trait(t) => &t.ident,
                Item::Type(t) => &t.ident,
                Item::Const(c) => &c.ident,
                Item::Static(s) => &s.ident,
                Item::Macro(m) => {
                    let name = m
                        .ident
                        .as_ref()
                        .unwrap_or(&m.mac.path.segments.last().unwrap().ident);
                    bodies.push(Body::new(format!("{name}!"), item, ""));
                    continue;
                }
                Item::Impl(i) => {
                    implementations.push(i.to_token_stream().to_string());
                    let mut outer = i.clone();
                    outer.items.retain(|m| !matches!(m, ImplItem::Fn(_)));
                    let header = outer.to_token_stream().to_string();
                    let owner = i.self_ty.to_token_stream().to_string().replace(' ', "");
                    for m in &i.items {
                        if let ImplItem::Fn(f) = m {
                            let name = format!("{owner}::{}", f.sig.ident);
                            bodies.push(Body::new(name, m, &header));
                        }
                    }
                    continue;
                }
                Item::Use(_) | Item::ExternCrate(_) | Item::Mod(_) => {
                    item.to_tokens(&mut scope);
                    continue;
                }
                _ => continue,
            };
            bodies.push(Body::new(name.to_string(), item, ""));
        }
        Self {
            scope: scope.to_string(),
            bodies,
            implementations,
            complete: digest(tree.to_token_stream().to_string()),
        }
    }

    pub fn at(&self, line: usize) -> &Body {
        let mut matches = self.bodies.iter().filter(|b| b.covers(line));
        let body = matches
            .next()
            .unwrap_or_else(|| panic!("no enclosing item at {line}"));
        assert!(matches.next().is_none(), "ambiguous item at {line}");
        body
    }

    pub fn named(&self, name: &str) -> Result<&Body, String> {
        let mut found = self.bodies.iter().filter(|b| b.name == name);
        let item = found.next().ok_or_else(|| format!("missing {name}"))?;
        if found.next().is_some() {
            return Err(format!("ambiguous {name}"));
        }
        Ok(item)
    }

    pub fn exact(&self, name: &str, allowed: TokenStream, rule: &str) -> Result<(), String> {
        let actual = &self.named(name)?.text;
        let tokens = syn::parse2::<Item>(allowed)
            .unwrap()
            .to_token_stream()
            .to_string();
        if *actual == tokens {
            return Ok(());
        }
        let pos = actual
            .chars()
            .zip(tokens.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let short = |s: &str| {
            s.chars()
                .skip(pos.saturating_sub(26))
                .take(96)
                .collect::<String>()
        };
        Err(format!(
            "{rule} {name} at {pos} got {} expected {}",
            short(actual),
            short(&tokens)
        ))
    }
}

#[derive(Default)]
pub(super) struct Project(BTreeMap<String, Unit>);

impl Project {
    pub fn replace(&mut self, file: &str, unit: Unit) {
        self.0.insert(file.into(), unit);
    }

    pub fn get(&mut self, file: &str) -> &Unit {
        self.0
            .entry(file.into())
            .or_insert_with(|| Unit::parse(&read(file)))
    }
}
