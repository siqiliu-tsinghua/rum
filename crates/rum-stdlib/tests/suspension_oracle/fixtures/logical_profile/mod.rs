//! Logical control counters and installed diagnostics run in isolated flag modes.
mod control;
mod installed;
mod settled;
mod vm;

use crate::oracle::support::{faults, session};
use std::process::Command;

const MODES: [&str; 5] = ["disabled", "lexical", "timing", "cache", "all"];
const CHILD_MODE: &str = "RUM_ORACLE_PROFILE_CHILD";

fn command(executable: &std::path::Path, mode: &str, test: &str) -> Command {
    let mut command = Command::new(executable);
    command.args(["--exact", test, "--nocapture", "--test-threads=1"]);
    for (name, _) in std::env::vars().filter(|(k, _)| k.starts_with("RUM_PROFILE_")) {
        command.env_remove(name);
    }
    command
        .env(CHILD_MODE, mode)
        .env("RUM_PROFILE_EVALUATION_CACHE_INCREMENTAL", "0");
    if mode != "disabled" {
        command.env("RUM_PROFILE_LEXICAL_SUBSTITUTION", "1");
    }
    if matches!(mode, "timing" | "all") {
        for name in [
            "BUILTIN_TIMING",
            "DEFINITION_RULE_TIMING",
            "RULE_RHS_TIMING",
        ] {
            command.env(format!("RUM_PROFILE_{name}"), "1");
        }
    }
    if matches!(mode, "cache" | "all") {
        command.env("RUM_PROFILE_EVALUATION_CACHE", "1");
    }
    if mode == "all" {
        for name in [
            "DETAIL",
            "SHAPES",
            "BINDINGS",
            "SOURCES",
            "SOURCE_FINGERPRINTS",
            "PROVENANCE",
        ] {
            command.env(format!("RUM_PROFILE_LEXICAL_{name}"), "1");
        }
    }
    command
}

#[test]
fn logical_counter_port() {
    if let Ok(mode) = std::env::var(CHILD_MODE) {
        assert!(MODES.contains(&mode.as_str()));
        assert!(session::new().vm_pause_handle().is_some());
        vm::run(&mode);
        control::run(&mode);
        control::run_a2(&mode);
        faults::assert_all();
        return;
    }
    let executable = std::env::current_exe().unwrap();
    let mut failed_modes = Vec::new();
    for mode in MODES {
        let output = command(
            &executable,
            mode,
            "oracle::fixtures::logical_profile::logical_counter_port",
        )
        .output()
        .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        if !output.status.success() || !stdout.contains("test result: ok. 1 passed") {
            eprintln!(
                "{mode} {stdout} {}",
                String::from_utf8_lossy(&output.stderr)
            );
            failed_modes.push(mode);
        } else {
            print!("{stdout}");
        }
    }
    assert!(
        failed_modes.is_empty(),
        "failed profile modes: {failed_modes:?}"
    );
}
