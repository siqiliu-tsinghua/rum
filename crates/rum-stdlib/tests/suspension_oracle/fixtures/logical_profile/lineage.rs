//! D1's loss ledger describes the old deliveries. Its expanded records must
//! reproduce both green reports byte for byte. Live program receipts and
//! ten-field observations are independent of those historical losses.
use super::{BINDINGS, REQUIRED, lp};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

pub(super) fn digest(data: &str) -> String {
    format!("{:x}", Sha256::digest(data.as_bytes()))
}

pub(super) fn history(mode: &str) {
    let (losses, hash) = match mode {
        "disabled" => (
            0,
            "d5c301f90f7c0803c072cdbb3e7147afda2e82a8b1218c6f6fde45863767d3bc",
        ), // 1592 key records
        "lexical" => (
            15463,
            "a97a7007532bb2b68026c45d3447371d228e404bb8a6447031ab46f376b8859b",
        ), // 1592 key records
        "timing" => (
            19468,
            "8b314d3a2b5f7c7eb38d19c3795b3e047fddb6deaa790f6b5ebdca027ff2c671",
        ), // 1592 key records
        "cache" => (
            18757,
            "ea5ba36dccb4a1064a91ffcbf804bb55d966da5cf062d83b41ad6bcdda760271",
        ), // 1592 key records
        "all" => (
            22772,
            "62d9f51056bf08432363bba77ba9edb22a28b93b003da316d226a208234c30ca",
        ), // 1592 key records
        _ => panic!("unknown LP01 mode {mode}"),
    };
    let mut rows = lp::expected_for(mode);
    rows.sort();
    assert_eq!(rows.len(), 1592 + losses);
    assert_eq!(
        rows.iter().filter(|r| r.starts_with("[\"loss\",")).count(),
        losses
    );
    let report = format!("[\n{}\n]\n", rows.join(",\n"));
    assert_eq!(digest(&report), hash);
    assert_eq!(
        digest(REQUIRED),
        "9084189cdfb2d9a60267ea766e5e8140fa20fa513848c84405d573398307c885"
    );
    assert_eq!(
        digest(BINDINGS),
        "fb136da928478e94abfc939fbbf432f6ca9949bb78f311887bfae0845234f272"
    );
    println!("LP01 historical {mode} D1 losses={losses} sha256={hash}");
}

// A phase can have several sites. Pin every corresponding source file and
// location in addition to requiring observations in the designated programs.
fn producers() -> BTreeMap<&'static str, Vec<String>> {
    let mut out = BTreeMap::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (phase, file, marker) in [
        (
            "definition-rule|down_value_rhs_eval",
            "profile/definitions",
            "Some(Source::DownValue) => \"down_value_rhs_eval\"",
        ),
        (
            "definition-rule|up_value_rhs_eval",
            "profile/definitions",
            "Some(Source::UpValue) => \"up_value_rhs_eval\"",
        ),
        (
            "runtime|set.finish",
            "prepared/assignments",
            "Phase::SetFinish",
        ),
        ("runtime|set.finish", "prepared/literal", "Phase::SetFinish"),
        (
            "runtime|set.prepare_lhs",
            "prepared/assignments",
            "Phase::SetPrepareLhs",
        ),
        (
            "runtime|evaluate_call.head_eval",
            "profile/plan",
            "Phase::EvaluateCallHeadEval",
        ),
        (
            "runtime|evaluate_call.resume_after_head",
            "profile/plan",
            "Phase::EvaluateCallResumeAfterHead",
        ),
        (
            "runtime|evaluate_call.dispatch",
            "profile/plan",
            "Phase::EvaluateCallDispatch",
        ),
        (
            "runtime|evaluate_inner_unstable.symbol",
            "profile/plan",
            "Some(EvaluateInnerUnstableSymbol)",
        ),
        (
            "runtime|evaluate_inner_unstable.call",
            "profile/plan",
            "Some(EvaluateInnerUnstableCall)",
        ),
        (
            "runtime|evaluate_atom_fast_path.call",
            "profile/plan",
            "EvaluateAtomFastPathCall",
        ),
        (
            "runtime|catch.body.evaluate",
            "scope/mod",
            "Key::CatchBodyEvaluate",
        ),
        (
            "runtime|catch.resume_after_body",
            "profile/ranges",
            "Phase::CatchResumeAfterBody",
        ),
        (
            "runtime|evaluate.once_unstable",
            "profile/plan",
            "EvaluateOnceUnstable",
        ),
        (
            "runtime|module.resume_initializers",
            "guest/mod",
            "PhaseKey::ModuleInitializers",
        ),
    ] {
        let file = format!("crates/rum-runtime/src/runtime/vm/{file}.rs");
        let source = fs::read_to_string(root.join(&file)).unwrap();
        let stamp = lp::fingerprint(&[&file, &source]);
        let sites: Vec<_> = source
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(marker))
            .map(|(index, _)| format!("{file}:{}@{stamp}", index + 1))
            .collect();
        assert!(
            !sites.is_empty(),
            "missing VM producer {phase} {file} {marker}"
        );
        out.entry(phase).or_insert_with(Vec::new).extend(sites);
    }
    out
}

pub(super) fn bindings(active: &[&Vec<&str>], bindings: &[Vec<&str>]) {
    let producers = producers();
    let mut successors = BTreeMap::new();
    for b in bindings {
        let r = active.iter().find(|r| r[16] == b[0]).unwrap();
        assert_eq!((r[17], r[18], r[21]), (b[3], b[4], b[2]));
        let row = format!(
            "{}\t{}\t{}\t{}\t{}",
            r[17],
            r[18],
            r[19],
            producers[b[4]].join(","),
            b[0]
        );
        assert!(
            successors
                .insert(b[0].parse::<usize>().unwrap(), row)
                .is_none()
        );
    }
    let actual = successors.into_values().collect::<Vec<_>>();
    if std::env::var_os("RUM_DUMP_LP_PRODUCERS").is_some() {
        for row in &actual {
            println!("LP01 PRODUCER\t{row}");
        }
    }
    let frozen = include_str!("../../inventory/logical-profile-vm.tsv")
        .lines()
        .map(String::from)
        .collect::<Vec<_>>();
    lp::exact(&frozen, &actual).unwrap();
    let mut stale = actual;
    stale[0].push_str("@stale");
    assert!(lp::exact(&frozen, &stale).is_err());
    println!("LP01 CONTROL stale VM producer RED");
}

// D1 VM projections reconstructed from the queued and resumed logical
// vectors, frozen plan IDs and producer/consumer bindings. Keep the exact
// report contract alongside the historical loss ledger and native counters.
pub(super) fn check_projection(mode: &str, path: &Path) {
    let expected = match mode {
        "disabled" => "d5c301f90f7c0803c072cdbb3e7147afda2e82a8b1218c6f6fde45863767d3bc",
        "lexical" => "37f29bb7bd816f609bad1060baff5d7f2996cb1f88a9a25d3f918899c079d06b",
        "timing" => "56fd30ae503f60b8d41dd1c5db15d57d5729ef22f70689a4c51819a9dde9bbf6",
        "cache" => "60e2bc95da25e45fa06b8e6ddd0d11f543ff307e5beb7bb9bf1c6abf62ebc299",
        "all" => "6d5d9f4657266b8e4e8b1c0c7ccd540b24e4bc9e89702761e5c1194ed64c93bc",
        _ => panic!("unknown LP01 mode {mode}"),
    };
    let report = fs::read_to_string(path).unwrap();
    assert_eq!(digest(&report), expected, "{mode} VM projection drift");
    // Preserve the row count and valid JSON while changing the delivery
    // or attribution. Disabled collection has key rows only.
    let changed = if mode == "disabled" {
        report.replacen(r#","queued""#, r#","resumed""#, 1)
    } else {
        report.replacen(r#","LP0"#, r#","LP9"#, 1)
    };
    assert_ne!(digest(&changed), expected);
    println!("LP01 CONTROL changed VM projection RED {mode}");
}
