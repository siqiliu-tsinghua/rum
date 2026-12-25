//! The private VM table is independent of registration. Compile the actual
//! pure part of routes.rs and its inputs. This keeps its match arms and
//! driver predicates in one place and needs no kernel test export.
use super::root;
use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use syn::{Expr, Item};

pub(super) const ROUTES: &str = "crates/rum-runtime/src/runtime/vm/routes.rs";
pub(super) type Routes = BTreeMap<String, String>;

fn inputs(path: &str) -> TokenStream {
    let file = root().join("crates/rum-runtime/src/runtime/vm").join(path);
    let source = fs::read_to_string(file).unwrap();
    let mut items = TokenStream::new();
    for item in syn::parse_file(&source).unwrap().items {
        match &item {
            Item::Const(c) if c.ty.to_token_stream().to_string() == "& [& str]" => {}
            Item::Fn(f) if f.sig.ident == "needs_cursor" => {}
            _ => continue,
        }
        item.to_tokens(&mut items);
    }
    assert!(!items.is_empty(), "no route inputs from {path}");
    items
}

fn program(source: &str) -> TokenStream {
    let builtins = inputs("mod.rs");
    let loader = inputs("../builtins_context_loader/vm.rs");
    let leaves = inputs("routes/leaves.rs");
    let families = [
        "catalog.rs",
        "comparison.rs",
        "feedback.rs",
        "scope/mod.rs",
        "loops.rs",
        "lazy.rs",
        "prepared/mod.rs",
        "reconstruct/mod.rs",
        "retirement.rs",
    ]
    .map(|path| {
        let module = format_ident!("{}", path.split(['.', '/']).next().unwrap());
        let body = inputs(path);
        quote! {mod #module { #body }}
    });
    let mut definitions = TokenStream::new();
    let mut origins = vec![];
    for item in syn::parse_file(source).unwrap().items {
        match &item {
            Item::Use(_) | Item::Mod(_) => continue,
            Item::Struct(s) if s.ident == "Index" => break,
            Item::Const(c) if c.ident == "GROUPS" => {
                let Expr::Reference(r) = &*c.expr else {
                    panic!("indirect GROUPS")
                };
                let Expr::Array(a) = &*r.expr else {
                    panic!("indirect GROUPS")
                };
                for elem in &a.elems {
                    let Expr::Tuple(t) = elem else {
                        panic!("indirect route family")
                    };
                    let group = t.elems[1].to_token_stream().to_string().replace(' ', "");
                    origins.push(group.trim_start_matches("super::").to_owned());
                }
            }
            _ => {}
        }
        item.to_tokens(&mut definitions);
    }
    quote! {
        #![forbid(unsafe_code)]
        mod runtime {
            mod builtins_context_loader { pub mod vm { #loader } }
            pub mod vm {
                #builtins
                #(#families)*
                pub mod routes {
                    use super::BUILTINS;
                    mod leaves { #leaves }
                    #definitions
                    pub fn emit() {
                        let mut slot = 0;
                        let groups = [#(#origins),*];
                        assert_eq!(GROUPS.len(), groups.len());
                        for (&(owner, names), group) in GROUPS.iter().zip(groups) {
                            for &name in names {
                                let d = Descriptor::new(slot, owner, name);
                                assert_eq!(d.slot, slot);
                                slot += 1;
                                let plan = match (d.build, d.issue) {
                                    (true, None) => "Build".into(),
                                    (false, Some(issue)) => format!("Issue::{issue:?}"),
                                    (false, None) => "Specialized".into(),
                                    (true, Some(_)) => panic!("conflicting route for {name}"),
                                };
                                let mut deps = vec![];
                                let mut bits = d.drivers;
                                use DriverKind::*;
                                for (driver, label) in [(Feedback, "feedback"), (Library, "library"),
                                    (Association, "association"), (Array, "array"), (Iterator, "iterator")] {
                                    if bits & driver.bit() != 0 {
                                        bits &= !driver.bit();
                                        deps.push(label);
                                    }
                                }
                                assert_eq!(bits, 0);
                                if deps.is_empty() { deps.push("-"); }
                                println!("{name}\t{:?}\t{group}\t{plan}\t{}\t{}\t{}\t{}\t{}",
                                    d.owner, d.opcode.unwrap_or("-"), d.primitive(), d.scoped(),
                                    d.ignores_protection(), deps.join(","));
                            }
                        }
                    }
                }
            }
        }
        fn main() { runtime::vm::routes::emit(); }
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bounded() -> Command {
    let mut cmd = Command::new("python3");
    cmd.arg(root().join("scripts/run-bounded.py"))
        .args(["--timeout", "60", "--"]);
    cmd
}

pub(super) fn compile(source: &str) -> Routes {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("rum-descriptors-{}-{id}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir = Scratch(path);
    let input = dir.0.join("probe.rs");
    let binary = dir.0.join(format!("probe{}", std::env::consts::EXE_SUFFIX));
    fs::write(&input, program(source).to_string()).unwrap();
    let build = bounded()
        .args(["rustc", "+1.85.0", "--edition=2024", "-Dwarnings"])
        .arg(input)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "descriptor build: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = bounded().arg(binary).output().unwrap();
    assert!(
        run.status.success(),
        "descriptor execution: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let mut routes = Routes::new();
    for line in String::from_utf8(run.stdout).unwrap().lines() {
        let (name, descriptor) = line.split_once('\t').unwrap();
        assert!(
            routes
                .insert(name.to_owned(), descriptor.to_owned())
                .is_none(),
            "multiple VM descriptors for {name}"
        );
    }
    routes
}

pub(super) fn live() -> &'static Routes {
    static ROUTES_INDEX: OnceLock<Routes> = OnceLock::new();
    ROUTES_INDEX.get_or_init(|| compile(&fs::read_to_string(root().join(ROUTES)).unwrap()))
}
