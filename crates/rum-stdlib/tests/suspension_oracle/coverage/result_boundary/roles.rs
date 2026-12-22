//! Join the installed entry, E1 owner and actual descriptor. Phase::Tail
//! below is the positive FoldWhile tail, still a Continue for each callback.
use super::{COMPOUND, OPERATIONS};
use crate::oracle::{fixtures::primary::Descriptor, frozen, manifest};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const PREPARED: &str = "crates/rum-stdlib/src/functional_ops/feedback/prepared.rs";
const CONTROL: &str = "crates/rum-stdlib/src/control_flow.rs";
const ORDINARY: &str = "Middle,Twice,Error,AlreadyResumed,Nested";
const GUARD: &str = "Middle,Twice,Error,AlreadyResumed,Nested,Decline";
mod shared;

fn phases(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        COMPOUND => &[("sequence", "index")],
        "FoldPair" => &[("callback", "Step"), ("combiner", "Project")],
        "FoldWhile" | "NestWhile" | "NestWhileList" => {
            &[("callback", "Step"), ("predicate", "Predicate")]
        }
        _ => &[("callback", "Step")],
    }
}

fn extra(entry: &str) -> &'static [(&'static str, &'static str)] {
    match entry {
        "FoldPair.callback" => &[("projector-after-resume", "Step->Project")],
        "FoldWhile.callback" => &[
            ("test-after-resume", "Step->Predicate"),
            ("positive-tail", "Tail"),
        ],
        _ => &[],
    }
}

type Row<'a> = Vec<&'a str>;

fn unique<'a>(
    rows: impl Iterator<Item = &'a Row<'a>>,
) -> Result<BTreeMap<&'a str, &'a Row<'a>>, String> {
    let mut by_id = BTreeMap::new();
    for r in rows {
        if by_id.insert(r[0], r).is_some() {
            return Err(format!("duplicate {}", r[0]));
        }
    }
    Ok(by_id)
}

fn local(name: &str) -> bool {
    OPERATIONS.iter().any(|&(op, _)| op == name)
}

pub(super) fn check(
    catalog: &[Row],
    entries: &[&Row],
    registry: &[Descriptor],
) -> Result<String, String> {
    shared::inputs(catalog)?;
    let mut catalog = unique(catalog.iter().filter(|r| {
        local(r[0].trim_start_matches("System`"))
            || r[6] == PREPARED
            || r[7] == "eval_compound_expression"
    }))?;
    let effects = unique(entries.iter().copied())?;
    let vm = manifest::rows(include_str!("../../inventory/vm-feedback-c1.tsv"), 2);
    let mut vm = unique(vm.iter().filter(|r| local(r[0])))?;
    let mut expected = BTreeMap::new();
    let mut roles = BTreeSet::new();
    for &(name, handler) in OPERATIONS {
        let builtin = format!("System`{name}");
        let origin = catalog
            .remove(builtin.as_str())
            .ok_or_else(|| format!("missing {builtin}"))?;
        let (family, file) = if name == COMPOUND {
            ("control", CONTROL)
        } else {
            ("functional", PREPARED)
        };
        let installer = format!("crates/rum-stdlib/src/catalog/{family}.rs");
        let mut ids = vec![];
        for &(role, phase) in phases(name) {
            let entry = format!("{name}.{role}");
            let row = effects
                .get(entry.as_str())
                .ok_or_else(|| format!("missing {entry}"))?;
            let variants = if role == "predicate" { GUARD } else { ORDINARY };
            let lifecycle = format!("{file}#{handler}#{role}");
            let mut descriptors = vec![entry.clone()];
            expected.insert(entry.clone(), (entry.clone(), phase, variants));
            for &(suffix, cross) in extra(&entry) {
                let id = format!("{entry}/{suffix}");
                expected.insert(id.clone(), (entry.clone(), cross, variants));
                descriptors.push(id);
            }
            if row[1..]
                != [
                    builtin.as_str(),
                    role,
                    file,
                    handler,
                    "Frame",
                    &descriptors.join(","),
                    variants,
                    &lifecycle,
                    family,
                    "always",
                ]
            {
                return Err(format!("owner/phase {entry}"));
            }
            roles.insert(row[0]);
            ids.push(entry);
        }
        let ids = ids.join(",");
        if origin[1..10]
            != [
                "always",
                "stdlib",
                "Ordinary",
                "Evaluator.callPreparation",
                &installer,
                file,
                handler,
                "GuestEntries",
                &ids,
            ]
        {
            return Err(format!("binding {name}"));
        }
        if name != COMPOUND && vm.remove(name).map(|r| r[1]) != Some(&ids) {
            return Err(format!("VM roles {name}"));
        }
    }
    if !catalog.is_empty() || !vm.is_empty() || roles.len() != 17 || expected.len() != 20 {
        return Err("pilot root set".into());
    }
    // Machine-owned preparation and default evaluation have their own E1
    // descriptors. Input issuance and parsed answers are separate leaf roles.
    for &id in shared::IDS {
        let row = effects.get(id).ok_or_else(|| format!("missing {id}"))?;
        let (ids, variants) = shared::bind(id, row)?;
        roles.insert(id);
        for key in ids.split(',') {
            expected.insert(key.to_owned(), (id.to_owned(), "machine", variants));
        }
    }
    for row in effects.values() {
        if (local(row[1].trim_start_matches("System`"))
            || row[3] == PREPARED
            || local(row[0].split('.').next().unwrap())
            || matches!(row[1], "@evaluator" | "System`Input" | "System`InputString"))
            && !roles.contains(row[0])
        {
            return Err(format!("orphan role {}", row[0]));
        }
    }

    let mut witnesses = BTreeMap::new();
    for d in registry {
        let owner = d.id.split('.').next().unwrap();
        if !expected.contains_key(d.id)
            && !roles.contains(d.entry)
            && !local(owner)
            && !matches!(owner, "Input" | "InputString" | "Evaluator")
        {
            continue;
        }
        let Some((role, phase, variants)) = expected.remove(d.id) else {
            return Err(format!("orphan descriptor {}", d.id));
        };
        let mut required = variants.split(',').collect::<BTreeSet<_>>();
        if role != d.entry || d.boundary || d.variants.len() != required.len() {
            return Err(format!("descriptor {}", d.id));
        }
        for &v in d.variants {
            if !required.remove(format!("{v:?}").as_str()) {
                return Err(format!("variant {} {v:?}", d.id));
            }
            let f = (d.factory)(d.entry, v);
            // Declining argument preparation holds the input expression.
            let held =
                d.id == "primary.preparation" && v == crate::oracle::descriptors::Variant::Decline;
            if f.id != d.entry || f.pauses.is_empty() != held {
                return Err(format!("witness {} {v:?}", d.id));
            }
            witnesses.insert(
                format!("{} {phase} {v:?}", d.id),
                format!("{} {:?}", frozen::key(&f), f.lifecycle_pauses),
            );
        }
    }
    if !expected.is_empty() || witnesses.len() != 103 + 24 + 15 {
        return Err(format!("missing descriptors {expected:?}"));
    }
    // The D1 pool keys observations by fixture. Pin the other direction too
    // so exchanging the two factories on a single role cannot select a green
    // transcript belonging to a different phase.
    let mut hash = Sha256::new();
    for (id, key) in witnesses {
        hash.update(format!("{id}\t{key}\n"));
    }
    let witness = format!("{:x}", hash.finalize());
    if witness != "2214b67c675d6075dbe5b2bd7dfe24ebbbf4c8ea650c6b17df2770bf0ab42300" {
        return Err(format!("fixture/phase binding {witness}"));
    }
    Ok(witness)
}

pub(in crate::oracle) fn require_roles(catalog: &[Row], entries: &[&Row], registry: &[Descriptor]) {
    let witness = check(catalog, entries, registry).unwrap();
    println!("E2 phases local=17/20/103 shared=2/4/24 input=3/3/15 witness={witness}");
}
