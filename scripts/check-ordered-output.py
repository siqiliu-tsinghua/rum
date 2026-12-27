#!/usr/bin/env python3
"""Falsify ordered delivery in an isolated workspace, including raw controls.

Each edit must compile, leave the independent legacy witnesses green, and
produce exactly one named assertion with both predicted sides. Restoring the
source is mandatory even if the failure is unexpected.
"""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
from typing import NamedTuple


KERNEL = "crates/rum-runtime/src/runtime/"
PUBLISH = KERNEL + "session/session_requests/publication.rs"
HOST = "tests::ordered::"
REQUEST = "runtime::tests::session_requests::"
ORDER = REQUEST + "ordered::"
PROMPTS = ("rum> a\n! General::stop: message emitted\na\none> two> "
           "! General::stop: message emitted\nb\n19\nrum> ")
RAW = [
    "tests::editor_surface::host_eval_reports_value_messages_prints_and_structured_outputs",
    "runtime::tests::suspension_abandonment::capture_output::"
    "pause_keeps_raw_capture_buffers_and_handled_errors_for_nested_observers",
    REQUEST + "batch_boundary::public_file_cancel_nested",
    REQUEST + "batch_boundary::script_snapshot_and_guest_cancellation_controls",
    REQUEST + "api::eval_request_print_flood_trips_memory_ceiling_with_classified_termination",
]


class Mutant(NamedTuple):
    name: str
    file: str
    site: str
    edit: str
    witness: str
    reason: str
    left: object
    right: object


MUTANTS = [
    Mutant("prints-first", PUBLISH, "if print.at < message.at", "if true",
           HOST + "ordered_original_occurrences_and_legacy_projection", "Q1 emission order",
           ["A", "B", "stop"], ["A", "stop", "B"]),
    Mutant("restamp", KERNEL + "session/session_helpers.rs",
           "self.retain_accounted_messages(checkpoint, |message| {",
           "for m in self.split_accounted_messages(checkpoint) { self.push_accounted_messages(m); }"
           " self.retain_accounted_messages(checkpoint, |message| {",
           HOST + "ordered_selective_filter_does_not_restamp_survivors", "Q1 original survivor stamp",
           ["a", "b", "stop"], ["a", "stop", "b"]),
    Mutant("lost-on-rollback", KERNEL + "model/requests.rs", "*delivery = order;",
           "*delivery = order; delivery.prints.clear();",
           HOST + "lifecycle::ordered_file_rollback_keeps_deferred_public_print",
           "Q1 deferred print survives rollback", ["A", "cancel"], ["A", "B", "cancel"]),
    Mutant("replay", "crates/rum-repl/src/request.rs", "outcome.events_from(self.0)",
           "outcome.events_from(self.0.saturating_sub(1))",
           "tests::ordered_repl_suffix_once_at_two_prompts", "Q1 committed suffix exactly once",
           PROMPTS.replace("one> ", "one> a\n"), PROMPTS),
    Mutant("always-conservative", PUBLISH, "let message_cut = if restoring",
           "let message_cut = if true",
           HOST + "ordered_two_pause_filters_and_empty_mark", "Q1 empty capture mark",
           ["a"], ["a", "b"]),
    Mutant("premature", PUBLISH, "message_cut.min(print_cut)", "message_cut.max(print_cut)",
           HOST + "ordered_check_deferred_until_completion_or_cancel",
           "Q1 withheld earlier message", ["A", "B"], ["A"]),
    Mutant("charge-twice", KERNEL + "debug_tools/resources/memory/session.rs",
           ".saturating_add(order.committed.capacity() * size_of::<Occurrence>())",
           ".saturating_add(reported.prints.iter().map(String::capacity).sum::<usize>())"
           ".saturating_add(order.committed.capacity() * size_of::<Occurrence>())",
           ORDER + "ordered_report_has_one_payload_charge_and_capacity_for_each_queue",
           "Q1 one payload charge", 7, 0),
    Mutant("search-empty", KERNEL + "model/output_log.rs",
           "if through <= from || !self.has_after(from)", "if through <= from",
           "runtime::session::session_requests::publication::ordered_empty_pause_skips_history_searches",
           "Q1 empty pause must not search history", 2, 0),
    Mutant("clock-empty", KERNEL + "session/session_requests/checkpoint.rs",
           "if self.output_mark() == report.mark", "if false && self.output_mark() == report.mark",
           ORDER + "empty::ordered_empty_input_request_keeps_older_history_outside_its_cut",
           "Q1 zero-output request history", 2, 0),
    Mutant("later-blocker", KERNEL + "print_sink/ordered.rs",
           "self.messages.before_withheld(writer.through, at.before())",
           "writer.through",
           ORDER + "writer::ordered_writer_releases_an_older_line_before_a_different_message",
           "Q1 later blocker is distinct", [], ["released"]),
    Mutant("exceed-bound", KERNEL + "print_sink/ordered.rs",
           "> self.limit", "> self.limit.saturating_add(1024)",
           ORDER + "writer::ordered_writer_queue_limit_preserves_only_accepted_lines",
           "Q1 queue bound and failure order",
           ["stop", "kept", "full", "never"], ["stop", "kept", "memlim"]),
]


def check(src, features, label, mutant=None):
    work = src.parent
    log = work / (label + ".log")
    names = [mutant.witness] if mutant else [m.witness for m in MUTANTS]
    cmd = [sys.executable, "scripts/run-bounded.py", "--timeout", "900", "--",
           "cargo", "+1.85.0", "test", "--offline", "--frozen", "-j4", *features,
           "--no-fail-fast", "-p", "rum-runtime", "-p", "rum-host", "-p", "rum-repl",
           "--lib", "--", "--nocapture", "--test-threads=1", "--exact", *RAW, *names]
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"), TMPDIR=str(work / "tmp"),
               CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0")
    with log.open("w") as output:
        code = subprocess.run(cmd, cwd=src, env=env, stdout=output,
                              stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL).returncode
    text = log.read_text()
    green = RAW if mutant else RAW + names
    if not all(text.count(f"test {name} ... ok\n") == 1 for name in green):
        raise SystemExit(f"{label} missing clean controls, inspect {log}")
    if not mutant:
        if code or text.count("test result: ok.") != 3:
            raise SystemExit(f"{label} incomplete clean panel, inspect {log}")
        print(label, len(names), "ordered and", len(RAW), "legacy controls passed", flush=True)
        return

    left, right = json.dumps(mutant.left), json.dumps(mutant.right)
    failure = (f"assertion `left == right` failed: {mutant.reason}\n"
               f"  left: {left}\n right: {right}\n")
    if (code != 101 or text.count("test result: FAILED.") != 1
            or text.count("test result: ok.") != 2 or text.count("1 failed;") != 1
            or f"thread '{mutant.witness}' panicked" not in text or failure not in text):
        raise SystemExit(f"{label} missed its designated failure, inspect {log}")
    print(label, "rejected", mutant.witness, mutant.reason, left, "!=", right,
          "with", len(RAW), "legacy controls green", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    workspace = runpy.run_path(str(Path(__file__).with_name("check-settled-selections.py")))["workspace"]
    src = workspace(parser.parse_args().work_dir.resolve())
    for mode, features in [("default", []), ("no-default", ["--no-default-features"])]:
        check(src, features, mode + "-before")
        for mutant in MUTANTS:
            path = src / mutant.file
            saved = path.read_text()
            if saved.count(mutant.site) != 1:
                raise SystemExit(f"{mutant.name} expected one site for {mutant.site!r}")
            try:
                path.write_text(saved.replace(mutant.site, mutant.edit))
                check(src, features, mode + "-" + mutant.name, mutant)
            finally:
                path.write_text(saved)
        check(src, features, mode + "-restored")
    print("ordered output controls passed in both configurations")


if __name__ == "__main__":
    main()
