//! Same-image comparison in fresh processes so raw trace identities and profile flags are reproducible.
use super::*;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "hit",
        "MatchQ[gMicroWideMatcher[1,2],gMicroWideMatcher[1,2]]",
    ),
    (
        "miss",
        "MatchQ[gMicroWideMatcher[1,3],gMicroWideMatcher[1,2]]",
    ),
    ("head", "MatchQ[other[1,2],gMicroWideMatcher[1,2]]"),
    (
        "arity",
        "MatchQ[gMicroWideMatcher[1],gMicroWideMatcher[1,2]]",
    ),
    (
        "orderless",
        "SetAttributes[gMicroWideMatcher,Orderless]; MatchQ[gMicroWideMatcher[1,2],gMicroWideMatcher[2,1]]",
    ),
    (
        "flat",
        "SetAttributes[gMicroWideMatcher,Flat]; MatchQ[gMicroWideMatcher[1,gMicroWideMatcher[2,3]],gMicroWideMatcher[1,2,3]]",
    ),
    (
        "one",
        "SetAttributes[gMicroWideMatcher,OneIdentity]; MatchQ[gMicroWideMatcher[1],gMicroWideMatcher[1]]",
    ),
    (
        "hold",
        "MatchQ[gMicroWideMatcher[1,2],HoldPattern[gMicroWideMatcher[1,2]]]",
    ),
    (
        "verbatim",
        "MatchQ[gMicroWideMatcher[1,2],Verbatim[gMicroWideMatcher[1,2]]]",
    ),
    (
        "named",
        "MatchQ[gMicroWideMatcher[1,2],gMicroWideMatcher[x_,2]]",
    ),
    (
        "predicate",
        "MatchQ[gMicroWideMatcher[1,2],gMicroWideMatcher[x_?IntegerQ,2]]",
    ),
    (
        "condition",
        "MatchQ[gMicroWideMatcher[1,2],gMicroWideMatcher[x_,2]/;x==1]",
    ),
    (
        "sequence",
        "MatchQ[gMicroWideMatcher[1,2],gMicroWideMatcher[__Integer]]",
    ),
    (
        "subject-evaluated",
        "subject:=gMicroWideMatcher[1,2]; MatchQ[subject,gMicroWideMatcher[1,2]]",
    ),
    (
        "pattern-evaluated",
        "pat:=gMicroWideMatcher[1,2]; MatchQ[gMicroWideMatcher[1,2],pat]",
    ),
    (
        "redefine",
        "q[]:=MatchQ[gMicroWideMatcher[2,1],gMicroWideMatcher[1,2]]; before=q[]; gMicroWideMatcher[2,1]=gMicroWideMatcher[1,2]; {before,q[]}",
    ),
    (
        "reattr",
        "q[]:=MatchQ[gMicroWideMatcher[2,1],gMicroWideMatcher[1,2]]; before=q[]; SetAttributes[gMicroWideMatcher,Orderless]; {before,q[]}",
    ),
    (
        "dynamic-head",
        "q[]:=MatchQ[gMicroWideMatcher[1,2],other[1,2]]; {q[],Block[{gMicroWideMatcher=other},q[]],q[]}",
    ),
    ("rule-list", "rulesSimple={a->1,b->2,c->3}; a/.rulesSimple"),
    (
        "rebind-key",
        "rulesSimple={a->1,b->2,c->3}; before=rulesSimple; a=9; {before,rulesSimple}",
    ),
    (
        "dynamic-key",
        "rulesSimple={a->1,b->2,c->3}; {Block[{a=9},rulesSimple],rulesSimple}",
    ),
    ("delayed", "rulesSimple:={a->1,b->2,c->3}; a/.rulesSimple"),
    (
        "interruptible-pattern",
        "MatchQ[gMicroWideMatcher[1,2],gMicroWideMatcher[x_,2]/;(InputString[\"test\"]==\"yes\")]",
    ),
    (
        "interruptible-subject",
        "MatchQ[If[InputString[\"subject\"]==\"yes\",gMicroWideMatcher[1,2],0],gMicroWideMatcher[1,2]]",
    ),
];

const TEST: &str = "exact_match::prepared_match_observation_modes_agree_with_the_general_matcher";

fn arm(mode: &str, ordinary: bool) {
    let _lease = Session::logical_profile_test_acquire();
    let (mut stops, mut inputs) = (0, 0);
    for &(label, source) in CASES {
        let mut s = Session::new_suspension_vm();
        rum_stdlib::install_core(&mut s);
        if mode == "trace" {
            s.enable_tracing(true);
        }
        if mode == "meter" {
            let mut limits = s.resource_limits();
            limits.eval_memory_limit = Some(100_000_000);
            s.set_resource_limits(limits);
        }
        if ordinary || mode == "step" {
            let handle = s.vm_pause_handle().unwrap();
            if mode == "step" {
                handle.request_pause();
            }
        }
        let mut result = s.eval_request(source);
        loop {
            match result {
                Ok(done) => {
                    assert!(done.termination.is_none(), "{label} {done:?}");
                    println!("MATCH ROW {label} {done:?}");
                    break;
                }
                Err(wait) if wait.error == SessionRequestError::Paused => {
                    stops += 1;
                    assert!(stops <= 984, "{label}");
                    println!("MATCH STOP {label} {wait:?}");
                    result = s.resume_paused_vm_request(true);
                }
                Err(wait) if matches!(wait.error, SessionRequestError::InputRequired { .. }) => {
                    inputs += 1;
                    assert!(inputs <= 2, "{label}");
                    println!("MATCH INPUT {label} {wait:?}");
                    result = s.resume_eval_request_with_input("yes");
                }
                Err(e) => panic!("{label} {e:?}"),
            }
        }
    }
    if matches!(mode, "lexical" | "builtin" | "rhs") {
        let mut rows = Session::logical_profile_test_rows();
        assert!(!rows.is_empty(), "empty {mode} profile");
        rows.sort();
        println!("MATCH PROFILE {rows:?}");
    }
    let flag = match mode {
        "lexical" => Some("LEXICAL_PROFILE_ENABLED"),
        "cache" => Some("EVALUATION_CACHE_PROFILE_ENABLED"),
        "builtin" => Some("BUILTIN_TIMING_ENABLED"),
        "rhs" => Some("RULE_RHS_TIMING_ENABLED"),
        _ => None,
    };
    if let Some(flag) = flag {
        let snapshot = rum_runtime::test_logical_profile_snapshot();
        assert_eq!(snapshot.flags[flag], 1, "{mode} flag");
        println!("MATCH COUNTERS {:?}", snapshot.logical);
    }
    assert_eq!(stops, if mode == "step" { 984 } else { 0 });
    assert_eq!(inputs, 2);
}

fn transcript(mode: &str, ordinary: bool) -> Vec<String> {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env("RUM_TEST_EXACT_MODE", mode)
        .env("RUM_TEST_EXACT_ORDINARY", if ordinary { "1" } else { "0" });
    let flags = [
        (
            "RUM_PROFILE_LEXICAL_SUBSTITUTION",
            matches!(mode, "lexical" | "builtin" | "rhs"),
        ),
        ("RUM_PROFILE_EVALUATION_CACHE", mode == "cache"),
        ("RUM_PROFILE_BUILTIN_TIMING", mode == "builtin"),
        ("RUM_PROFILE_RULE_RHS_TIMING", mode == "rhs"),
    ];
    for (flag, enabled) in flags {
        cmd.env(flag, if enabled { "1" } else { "0" });
    }
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{mode}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once("MATCH ").map(|(_, row)| row.to_owned()))
        .collect()
}

#[test]
fn prepared_match_observation_modes_agree_with_the_general_matcher() {
    if let Ok(mode) = std::env::var("RUM_TEST_EXACT_MODE") {
        arm(
            &mode,
            std::env::var("RUM_TEST_EXACT_ORDINARY").as_deref() == Ok("1"),
        );
        return;
    }
    for mode in [
        "plain", "trace", "meter", "lexical", "cache", "builtin", "rhs", "step",
    ] {
        let ordinary = transcript(mode, true);
        let candidate = transcript(mode, false);
        assert_eq!(candidate.len(), ordinary.len(), "{mode}");
        for (row, expected) in candidate.iter().zip(&ordinary) {
            assert_eq!(row, expected, "{mode}");
        }
        let count = |prefix: &str| {
            candidate
                .iter()
                .filter(|line| line.starts_with(prefix))
                .count()
        };
        assert_eq!(count("ROW "), 24);
        println!(
            "exact harness {mode} rows={} pauses={} inputs={} per arm",
            count("ROW "),
            count("STOP "),
            count("INPUT ")
        );
    }
}
