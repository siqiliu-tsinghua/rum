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
    "inlets\t46\t622be57dc9be7851ee4bf57b44329c60085b8aba4319e5d758fc502a6c033ab3",
    "library\t137\t1079\t1adbe27891725193f9f255cbbcea1ff470ba8a3a09f16844e74c397eb178c718",
    "lowered\t347\t79cfffad6888c05686a6cc9310f49bbccb97c502be5f35d3acfd33e12664b84b",
    "graph\t1840\t1498\t2904\t7cfbc8663f05bf7585b75516c90cd0a5862766fed1182a8611011d4af46e6328",
    "initializers\t74\taa8f52a6ac3e6a7fd6eaceedafc86c0ba0d5a74173b535f4ae4e08cda0182e99",
    "expanded\t43\t28aca4a37fed5617bc1ca442d1a1db25252fff769e1cc370940e2f8ee53541c7",
    "callbacks\t128\tfe73db9f601badf8691af269bf17597a64cf61e0dc9265e540c21641d241277f",
    "neighbors\t148\t4284\tc4e791bfdbf69dffafffc33a9359ac399d6e06f1a597b4f03ee5fa0c7f937d78",
];

const NO_HASH: &[&str] = &[
    "catalog\t22f2732a55e28d0a831e419f0661796b6f0e2b75ca91f33555602290dba5e69d",
    "inlets\t46\t622be57dc9be7851ee4bf57b44329c60085b8aba4319e5d758fc502a6c033ab3",
    "library\t134\t1076\t02c344f00b11313ce0efbeb13bdb5ba6fa775cdabcca6ba5ce0f0f317136d9dd",
    "lowered\t347\t79cfffad6888c05686a6cc9310f49bbccb97c502be5f35d3acfd33e12664b84b",
    "graph\t1840\t1498\t2907\t16de47394c8ad9579e9a24c9c5e6908e227303d9e6254d8297822556bdc4b0d0",
    "initializers\t72\t59ab0db965c2c25c70f57cfd5a01c935bd6f9be512652f2c0450ad9f13629ff6",
    "expanded\t43\tb1154fac32f08993473180204aba68c0442c7d7344cbc9bdc12a58a6f867514b",
    "callbacks\t128\ta1aff7d3ad41be4579f6154f91b5f905e7f2850818654ed8e85706fbd488e940",
    "neighbors\t148\t4284\t686e83995234c30ee3e9ae4d4f3dc88af0df16f6b0ea16b2f4b1842f14b84502",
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
    assert_eq!((bodies.len(), actual.len()), (347, 243));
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
