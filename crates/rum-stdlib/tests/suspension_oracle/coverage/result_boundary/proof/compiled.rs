//! Compiler facts are reconstructed in an isolated, bounded production
//! build. These signatures cover the *other* edges too, including glue
//! between project instances. They are never used to seed the traversal.
use super::{COMPOUND, OPERATIONS, items, policy, source::Project, workspace};
use std::{
    collections::BTreeMap,
    process::{Command, Stdio},
};

const BODIES: &str = concat!(
    include_str!("frames.tsv"),
    include_str!("cursor.tsv"),
    include_str!("values.tsv"),
    include_str!("trace.tsv"),
);

const HASH: &[&str] = &[
    "catalog\tcdbd4c2f304958e50e5c9b2c948bdb5a62150324fe8a57677aa266db512581b0",
    "inlets\t48	254d97274324730059b4de1954617404d8afa48b097d63355136c2795ecb2fa8",
    "library\t146	1630	4b3812b65bb30c72af2339f17e8caed2c2a0b8c2c6176844ace392db797e6817",
    "lowered\t1193	e57d4d882c165f841207a8485419c85dc17ed483a3cdb43fc785277496d705d9",
    "graph\t4234	1502	7170	4f64911b8ac4478e8e076d782992771e3122853d5a25eb18b37e8171147ec47d",
    "initializers\t74\t7a2d3cb2f30b3e5e3e55d88218461330182e1c4978d976c840174cb809758235",
    "expanded\t44	3acba2a0523b173716fff6d9c2c2624e36c384a624f7122ce1c29478d174131f",
    "callbacks\t130\t82e325197cd50c917f86d4bed21163cd654347fb9be55a7c830ad157b6f5c832",
    "neighbors\t212	5269	d5ad2e40648989e5601f5c5367530025a2859de2e1d73b27ff1b445bab449b7a",
];

const NO_HASH: &[&str] = &[
    "catalog\t22f2732a55e28d0a831e419f0661796b6f0e2b75ca91f33555602290dba5e69d",
    "inlets\t48	254d97274324730059b4de1954617404d8afa48b097d63355136c2795ecb2fa8",
    "library\t143	1627	23c2c927737fbb46017ab78d6514671bb778cff97ca11d21b01d1326e85e3702",
    "lowered\t1193	e57d4d882c165f841207a8485419c85dc17ed483a3cdb43fc785277496d705d9",
    "graph\t4234	1502	7173	e288192f722f69cc746b4f0b4953f018fb5a2575c880a4bfc650f8641fe70ba3",
    "initializers\t72\t00b3d51049b5da8b0c881b514b6948eedb8fe005e2cac516d4b4ba06e5603a45",
    "expanded\t44	b1eb38e9a339ff9c402d0e738fa2e17bb36aa517b9f92b7cba78519f296ef68a",
    "callbacks\t130\t28e6cff242ed5c343190c0854073a7e71279efea3a528a2474d655b40e607c5f",
    "neighbors\t212	5269	c3aa8f12b106a9a059ba39e671555dc0d7147dd4b9229777bdec43fee6983fb2",
];

fn production() -> String {
    let base = workspace();
    let script = base
        .join("crates/rum-stdlib/tests/suspension_oracle/coverage/result_boundary/compiler/run.py");
    let output = Command::new("python3")
        .arg(base.join("scripts/run-bounded.py"))
        .args(["--timeout", "650", "--", "python3", "-B"])
        .arg(script)
        .arg(base)
        .arg(env!("CARGO_TARGET_TMPDIR"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "E2 compiler failed {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout[output.stdout.len().saturating_sub(3000)..]),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn check(project: &mut Project, lines: &str, expected: &[&str]) {
    let mut specs = BTreeMap::new();
    let mut bodies = vec![];
    let mut neighbors = vec![];
    let mut facts = vec![];
    for line in lines.lines() {
        if let Some(binding) = line.strip_prefix("binding\t") {
            let (name, target) = binding.split_once('\t').unwrap();
            assert!(specs.insert(name, target).is_none(), "duplicate {name}");
        } else if line.starts_with("body\t") {
            bodies.push(line);
        } else if line.starts_with("policy\t") {
            neighbors.push(line);
        } else if !line.is_empty() {
            println!("E2 {line}");
            facts.push(line);
        }
    }
    for &(name, handler) in OPERATIONS {
        let path = if name == COMPOUND {
            "control_flow"
        } else {
            "functional_ops::feedback::prepared"
        };
        let target = format!("rum_stdlib::{path}::{handler}");
        assert_eq!(
            specs.remove(name),
            Some(target.as_str()),
            "wrong entry {name}"
        );
    }
    assert!(specs.is_empty(), "orphan bindings {specs:?}");
    let actual = items::actual(project, &bodies);
    items::compare(&actual, BODIES).unwrap();
    assert_eq!((bodies.len(), actual.len()), (1193, 682));
    if expected == HASH {
        items::controls(project, &bodies, BODIES);
    }
    let policy = policy::neighbors(project, &neighbors, expected == HASH);
    println!("E2 {policy}");
    facts.push(&policy);
    assert_eq!(facts, expected);
}

#[test]
fn installed_targets_and_reachable_bodies_are_exact() {
    let transcript = production();
    let main = transcript.strip_prefix("feature\thash\n").unwrap();
    let (main, other) = main.split_once("feature\tno-hash\n").unwrap();
    let (other, controls) = other.split_once("rejected\tswap\t").unwrap();
    let mut project = Project::default();
    check(&mut project, main, HASH);
    check(&mut project, other, NO_HASH);
    println!("E2 compiled mutant {controls}");
    let (rejected, results) = controls
        .split_once("\nrestored\tswap\talias\thidden\tescape\tstored\texpansion\n")
        .unwrap();
    let declared = rejected
        .lines()
        .filter_map(|l| l.strip_prefix("declared\t"))
        .collect::<Vec<_>>();
    assert_eq!(declared.len(), 1);
    items::declared_helper(declared[0]);
    for label in ["alias", "hidden", "escape", "stored", "expansion"] {
        assert_eq!(
            rejected
                .lines()
                .filter(|line| line.starts_with(&format!("rejected\t{label}\t")))
                .count(),
            1
        );
    }
    for label in ["control", "sequence", "feedback", "restored"] {
        assert_eq!(
            results
                .lines()
                .filter(|line| line.starts_with(&format!("semantic\t{label}\t")))
                .count(),
            1
        );
    }
    assert_eq!(
        results
            .lines()
            .filter(|line| line.starts_with("witness\t"))
            .count(),
        5
    );
}
