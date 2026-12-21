//! Observe actual C02 reads and retain the B04 read fixture after production
//! cloning moves into the private rule builder. Rust facts grant no receipt.
use super::super::{
    super::{regions, source},
    oracle::{json, offset},
};
use super::*;
use std::{fs, process::Command};

#[test]
fn local_option_read_claims_match_stable_rustc() {
    let source = source::production();
    let index = Interfaces::shared_production();
    let marks = Marks::contracts(tests::records()).unwrap();
    let f = resolve::function(
        &source,
        &format!("{}::evaluate_runtime_option_expr", regions::SESSION),
    )
    .unwrap();
    let (production, mut targets_seen) = claims(
        &index,
        &marks,
        f,
        &source.files[&f.site.file],
        "option_C02",
        "__b542_option_reads",
    );
    for id in ["I01", "I02", "I04", "B05", "B13"] {
        assert!(
            targets_seen.contains(&super::super::contracts::target(id)),
            "missing live {id}"
        );
    }
    let mut fixture = tests::function(&source, tests::READS);
    fixture.site.file = "fixture:reads::READS".into();
    let (fixture, fixture_targets) = claims(
        &index,
        &marks,
        &fixture,
        tests::READS,
        "retained_clone_fixture",
        "__b543_clone_reads",
    );
    assert!(fixture_targets.contains(&super::super::contracts::target("B04")));
    targets_seen.extend(fixture_targets);
    for id in ["I01", "I02", "I04", "B04", "B05", "B13"] {
        assert!(
            targets_seen.contains(&super::super::contracts::target(id)),
            "missing {id}"
        );
    }
    let dir = source::workspace()
        .join("target/brief-540/oracle-reads")
        .join(if cfg!(feature = "hash") {
            "hash"
        } else {
            "no-default-features"
        });
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("claims.json"),
        format!("[{production},{fixture}]\n"),
    )
    .unwrap();
    let features = if cfg!(feature = "hash") {
        "hash"
    } else {
        "no-default-features"
    };
    let fingerprint =
        super::super::super::compiler_oracle::cache::fingerprint(&dir, &["claims.json"], features);
    if let Some(output) = super::super::super::compiler_oracle::cache::reuse(&dir, &fingerprint) {
        print!("{output}");
        return;
    }
    let result = Command::new("python3")
        .arg(source::workspace().join("scripts/run-bounded.py"))
        .args(["--timeout", "900", "--", "python3"])
        .arg(
            source::workspace()
                .join("crates/rum-stdlib/src/tests/retention_closure/local/reads/oracle.py"),
        )
        .arg(source::workspace())
        .arg(&dir)
        .arg(features)
        .output()
        .unwrap();
    fs::write(
        dir.join("harness.log"),
        [result.stdout.as_slice(), result.stderr.as_slice()].concat(),
    )
    .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let output = String::from_utf8_lossy(&result.stdout);
    super::super::super::compiler_oracle::cache::record(&dir, &fingerprint, &output);
    print!("{output}");
}

fn claims(
    index: &Interfaces,
    marks: &Marks,
    f: &Function,
    text: &str,
    name: &str,
    ident: &str,
) -> (String, BTreeSet<Id>) {
    let report = check(index, f, marks);
    let body = Site::new(&f.site.file, f.body().span());
    let start = offset(text, body.start);
    let end = offset(text, body.end);
    let mut claims = vec![];
    let mut targets_seen = BTreeSet::new();
    for (site, ty) in &report.facts {
        if matches!(ty, ExactTy::Function(_)) || site.start < body.start || site.end > body.end {
            continue;
        }
        if matches!(ty, ExactTy::Reference(_, true)) {
            continue;
        }
        let raw = &text[offset(text, site.start)..offset(text, site.end)];
        let Ok(expr) = syn::parse_str::<syn::Expr>(raw) else {
            continue;
        };
        if !matches!(
            expr,
            syn::Expr::Path(_)
                | syn::Expr::Lit(_)
                | syn::Expr::Call(_)
                | syn::Expr::MethodCall(_)
                | syn::Expr::Binary(_)
                | syn::Expr::Index(_)
        ) {
            continue;
        }
        // Constructor/function identifiers and all unknown expressions remain
        // outside this claim set. Index places are borrowed by the carrier.
        let targets = report.targets.get(site).cloned().unwrap_or_default();
        let allowed =
            ["I01", "I02", "I04", "B04", "B05", "B13"].map(super::super::contracts::target);
        let selected = targets
            .intersection(&allowed.into_iter().collect())
            .cloned()
            .collect::<BTreeSet<_>>();
        if targets != selected {
            continue;
        }
        let place = matches!(syn::parse_str::<syn::Expr>(raw), Ok(syn::Expr::Index(_)));
        let adjustment = if selected.contains(&super::super::contracts::target("I02")) {
            json("&rum_core::expr::Expr")
        } else {
            "null".into()
        };
        targets_seen.extend(selected.iter().cloned());
        claims.push(format!("{{\"start\":{},\"end\":{},\"site\":{},\"exact\":{},\"place\":{},\"adjustment\":{},\"targets\":[{}]}}",
            offset(text,site.start)-start, offset(text,site.end)-start, json(&site.display()), json(&ty.spelling()), place, adjustment,
            selected.iter().map(|s| json(s)).collect::<Vec<_>>().join(",")));
    }
    let mut sig = f.sig();
    sig.ident = syn::Ident::new(ident, sig.ident.span());
    (
        format!(
            "{{\"name\":{},\"signature\":{},\"body\":{},\"claims\":[{}]}}",
            json(name),
            json(&tokens(&sig)),
            json(&text[start..end]),
            claims.join(",")
        ),
        targets_seen,
    )
}
