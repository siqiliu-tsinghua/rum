//! A duplicated file descriptor observes writes at the adapter. Reading two
//! pipes independently cannot establish order between stdout and stderr.
use super::*;
use std::io::{BufRead, BufReader};

const PROGRAM: &str = r#"Print["A"];Message[General::stop];Print["B"];7"#;
const ORDERED: &str = "A\n! General::stop: message emitted\nB\n7\n";

#[test]
fn scripting_install_checks_extract_before_publishing_to_either_output_mode() {
    let text = "x".repeat(65536);
    let complete = format!("List[\"{text}\", \"{text}\", \"{text}\"]\n");
    for (limit, expected) in [(850000, "blocked\n"), (8388608, complete.as_str())] {
        let source = format!(
            r#"MemoryConstrained[Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}],{limit},blocked]"#
        );
        let file = TempFile::new(&source);
        for mut args in [vec![], vec!["--ordered-output"]] {
            let mut batch = args.clone();
            batch.extend(["--file", file.path().to_str().unwrap()]);
            let out = run_cli(&batch);
            assert!(out.status.success());
            assert_eq!(stderr(&out), "");
            assert_eq!(stdout(&out), expected);
            // A 64 KiB literal exceeds the Windows command-line limit.
            let out = if cfg!(windows) {
                run_cli_with_stdin(&args, &source)
            } else {
                args.extend(["--eval", &source]);
                run_cli(&args)
            };
            assert!(out.status.success());
            assert_eq!(stderr(&out), "");
            assert_eq!(stdout(&out), expected);
        }
    }
}

fn transcript(args: &[&str], input: &str, status: i32) -> String {
    let capture = TempFile::new("");
    let output = fs::File::create(capture.path()).unwrap();
    let mut child = Command::new(cli_bin())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(output.try_clone().unwrap())
        .stderr(output)
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let code = child.wait().unwrap().code();
    let text = fs::read_to_string(capture.path()).unwrap();
    assert_eq!(code, Some(status), "{text}");
    text
}

#[test]
fn ordered_flag_is_explicit_for_eval_file_stdin_and_scripts() {
    let file = TempFile::new(PROGRAM);
    let path = file.path().to_str().unwrap();
    assert_eq!(
        transcript(&["--eval", PROGRAM], "", 0),
        "A\nB\n! General::stop: message emitted\n7\n"
    );
    for args in [
        &["--ordered-output", "--eval", PROGRAM][..],
        &["--ordered-output", "--file", path],
        &["--ordered-output", path],
        &["--ordered-output", "-"],
        &["--ordered-output"],
    ] {
        assert_eq!(transcript(args, PROGRAM, 0), ORDERED, "{args:?}");
    }
    let result = run_cli_with_stdin(
        &[
            "--ordered-output",
            "--eval",
            "Print[Global`$ScriptInput]; Message[General::stop]; Global`$ScriptArgs",
            "--",
            "--ordered-output",
        ],
        "stdin",
    );
    assert!(result.status.success());
    assert_eq!(stdout(&result), "stdin\nList[\"--ordered-output\"]\n");
    assert_eq!(stderr(&result), "! General::stop: message emitted\n");
}

#[test]
fn ordered_unblocked_first_line_reaches_reader_while_evaluating() {
    let mut child = Command::new(cli_bin())
        .args([
            "--ordered-output",
            "--eval",
            r#"Print["ready"];Pause[0.5];Print["late"];7"#,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    assert_eq!(first, "ready\n");
    let first_seen = std::time::Instant::now();
    let during = child.try_wait().unwrap();
    let mut tail = String::new();
    reader.read_to_string(&mut tail).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(during.is_none(), "unblocked print waited for completion");
    // A buffered final flush can still race try_wait. Require a substantial
    // fraction of the guest's half-second pause *after* reading the line.
    assert!(first_seen.elapsed() >= std::time::Duration::from_millis(100));
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(tail, "late\n7\n");
}

#[test]
fn ordered_provisional_output_and_file_rollback() {
    let source = r#"Print["A"]; Message[General::stop]; Print["B"]; Exit[6]"#;
    assert_eq!(
        transcript(&["--ordered-output", "--eval", source], "", 6),
        "A\n! General::stop: message emitted\nB\n"
    );
    let file = TempFile::new(source);
    assert_eq!(
        transcript(
            &["--ordered-output", "--file", file.path().to_str().unwrap()],
            "",
            6
        ),
        "A\nB\n"
    );
    for (source, expected) in [
        (
            r#"Print["A"];Quiet[(Message[General::stop];Message[First::nofirst];Print["B"];7),First::nofirst]"#,
            ORDERED,
        ),
        (
            r#"Print["A"];EvaluationData[(Message[General::stop];Print["B"];7),"OutputLog"];7"#,
            "A\nB\n7\n",
        ),
        (
            r#"Print["A"];Message[General::stop];Print["B"];ValueQ[Print["private"];2];7"#,
            ORDERED,
        ),
        (
            r#"Print["A"];Quiet[(Message[General::stop];Print["B"];7)]"#,
            "A\nB\n7\n",
        ),
    ] {
        assert_eq!(
            transcript(&["--ordered-output", "--eval", source], "", 0),
            expected
        );
    }
}

#[test]
fn ordered_unserviceable_input_drains_once_before_reason() {
    for (source, expected) in [
        (
            r#"Print["A"];Check[(Message[General::stop];Print["B"];InputString["p"];7),19]"#,
            "A\nB\n",
        ),
        (
            r#"Print["A"];Message[General::stop];Print["B"];InputString["p"]"#,
            "A\n! General::stop: message emitted\nB\n",
        ),
        (
            r#"WithCleanup[Print["start"];InputString["p"],Print["end"];Message[General::stop];Print["after"];Throw[1]]"#,
            "start\nend\n! General::stop: message emitted\nafter\n! Throw::nocatch: Uncaught Throw[1] returned to top level.\n",
        ),
        (
            r#"Unprotect[General];General::cancel="evaluation cancelled by host";WithCleanup[InputString["p"],Message[General::cancel];Print["B"]]"#,
            "! General::cancel: evaluation cancelled by host\nB\n",
        ),
    ] {
        assert_eq!(
            transcript(&["--ordered-output", "--eval", source], "", 1),
            format!("{expected}! input required: p\nerror: input required: p\n")
        );
    }
}

#[test]
fn ordered_long_blocked_stream_stops_before_exceeding_capacity() {
    let text = transcript(
        &[
            "--ordered-output",
            "--eval",
            r#"Message[General::stop];s=StringRepeat["x",65536];Do[Print[s],{256}];7"#,
        ],
        "",
        0,
    );
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("! General::stop: message emitted"));
    // A 128th 64 KiB payload would leave no room for the queue slots.
    let line = "x".repeat(65536);
    for index in 0..127 {
        assert!(lines.next() == Some(&line), "missing line {index}");
    }
    assert_eq!(
        lines.next(),
        Some("! General::memlim: evaluation exceeded MemoryConstrained limit (8388608)")
    );
    assert_eq!(lines.next(), Some("TerminatedEvaluation[\"MemoryLimit\"]"));
    assert!(lines.next().is_none());
}

#[test]
fn guest_notice_survives_even_when_cleanup_disables_the_runtime_notice() {
    let source = r#"Unprotect[General];General::cancel="evaluation cancelled by host";WithCleanup[InputString["p"],Message[General::cancel];Off[General::cancel]]"#;
    for args in [
        &["--eval", source][..],
        &["--ordered-output", "--eval", source],
    ] {
        assert_eq!(
            transcript(args, "", 1),
            "! General::cancel: evaluation cancelled by host\n! input required: p\nerror: input required: p\n"
        );
    }
}
