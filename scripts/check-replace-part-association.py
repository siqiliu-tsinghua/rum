#!/usr/bin/env python3
"""Falsify ReplacePart association selection and rebuilding in a disposable tree.

Each variant must compile, run its designated observer, and fail the specified
assertion. Check the intact tree again after restoring all mutations.
"""
import argparse
from pathlib import Path
import os
import runpy
import struct
import subprocess
import sys
from typing import NamedTuple


REPLACE = Path("crates/rum-runtime/src/runtime/kernel_data/structure_data/replace")
LANGUAGE = "tests::associations::replace_part::"
RUNTIME = "runtime::tests::structure_data::replace_part_association::"
CAPACITY = ("runtime::kernel_data::structure_data::replace::vm::tests::"
            "association_keys_ordinals_and_spans_charge_one_logical_claim_per_value")
BARE = ("tests::incidental_structure_ops_replace::"
        "replacepart_bare_association_keys_remain_nonselecting_position_patterns")


class Mutation(NamedTuple):
    name: str
    file: str
    original: str
    changed: str
    test: str
    reason: str
    left: str
    right: str


MUTATIONS = [
    Mutation("lost-key", "plan_application.rs",
             ".push(Expr::call_shared(head.clone(), SharedArgs::new(pair)));",
             ".push(pair.remove(1)); let _ = head;",
             LANGUAGE + "signed_positions_replace_values_and_keep_keys_in_insertion_order",
             'ReplacePart[<|"k"->1,"j"->2|>,1->9]',
             r'"Association[9, Rule[\"j\", 2]]"',
             r'"Association[Rule[\"k\", 9], Rule[\"j\", 2]]"'),
    Mutation("exposed-rule", "positions.rs",
             "flat_association_rule_parts(item).map(|(_, value)| value)", "Some(item)",
             LANGUAGE + "missing_positions_and_bare_keys_do_not_run_guards_or_append",
             'ReplacePart[<|"k"->1|>,{1,1}:>(9/;(Print["miss"];True))]',
             '["miss"]', "[]"),
    Mutation("split-claim", "guarded_plan.rs",
             "left.path == right.path",
             "left.rule_index == right.rule_index && left.path == right.path",
             LANGUAGE + "callbacks::keyed_positional_and_pattern_rivals_share_one_claim",
             'ReplacePart[<|x->1,y->2|>,{\n'
             '                    1:>(8/;(Print["early"];True)),\n'
             '                    Key[x]:>(9/;(Print["late"];True))}]',
             '["late", "early"]', '["late"]'),
    Mutation("retained-delay", "plan_application.rs",
             'SharedExpr::new(system_expr("Rule"))',
             'SharedExpr::new(system_expr("RuleDelayed"))',
             LANGUAGE + "callbacks::writeback_keeps_untouched_delays_and_aliases_and_skips_old_bodies",
             'a=<|x:>(Print["old"];1),y:>(Print["keep"];2)|>;b=a;\n'
             '                {ReplacePart[a,1:>(Print["new"];9)],b}',
             "[]", '["new"]'),
    Mutation("span-message", "vm.rs",
             's.push_message("ReplacePart","span",', 's.push_message("ReplacePart","argform",',
             LANGUAGE + "invalid_span_fails_closed_before_any_guard_runs",
             "invalid span diagnostics", '[("ReplacePart", "argform")]', '[("ReplacePart", "span")]'),
    Mutation("frozen-position", "replace_part.rs",
             "path: path.as_ref().to_vec(),", "path: vec![1],",
             RUNTIME + "native_frozen_candidates_keep_value_positions_across_rules",
             "frozen targets", '"Association[Rule[x, p[2]], Rule[y, 2]]"',
             '"Association[Rule[x, p[i]], Rule[y, p[9]]]"'),
    Mutation("pending-path", "vm.rs",
             "visit_vm_capacity(target.path.capacity(),", "visit_vm_capacity(target.path.len(),",
             CAPACITY, "pending path capacity", "0", str(20 * struct.calcsize("P"))),
]


def check(src, features, label, package, filters, mutation=None):
    work = src.parent
    log = work / (label + ".log")
    cmd = [sys.executable, "scripts/run-bounded.py", "--timeout", "900", "--",
           "cargo", "+1.85.0", "test", "--locked", "--offline", "--frozen",
           "-j4", *features, "-p", package, "--lib", "--", "--nocapture",
           "--test-threads=1", *filters]
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"), TMPDIR=str(work / "tmp"),
               CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0")
    with log.open("w") as out:
        code = subprocess.run(cmd, cwd=src, env=env, stdout=out, stderr=subprocess.STDOUT,
                              stdin=subprocess.DEVNULL).returncode
    body = log.read_text()
    if mutation:
        evidence = [f"thread '{mutation.test}' panicked",
                    f"assertion `left == right` failed: {mutation.reason}\n"
                    f"  left: {mutation.left}\n right: {mutation.right}\n",
                    "test result: FAILED. 0 passed; 1 failed;"]
        if code != 101 or not all(line in body for line in evidence):
            raise SystemExit(f"{label} missed its designated failure, inspect {log}")
        print(label, "rejected", mutation.test, mutation.left, "!=", mutation.right, flush=True)
    else:
        witnesses = [BARE] if BARE in filters else []
        witnesses.extend(m.test for m in MUTATIONS if any(m.test.startswith(f) for f in filters))
        if code or not witnesses or "test result: ok." not in body or not all(
                f"test {name} ... ok" in body for name in witnesses):
            raise SystemExit(f"{label} missing clean witnesses, inspect {log}")
        print(label, next(s for s in body.splitlines() if s.startswith("test result:")), flush=True)


def panel(src, features, label):
    check(src, features, label + "-language", "rum-stdlib", [LANGUAGE, BARE])
    check(src, features, label + "-runtime", "rum-runtime", [RUNTIME, CAPACITY])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    workspace = runpy.run_path(str(Path(__file__).with_name("check-settled-selections.py")))["workspace"]
    src = workspace(parser.parse_args().work_dir.resolve())
    for mode, features in [("default", []), ("no-default", ["--no-default-features"])]:
        panel(src, features, mode + "-before")
        for m in MUTATIONS:
            path = src / REPLACE / m.file
            original = path.read_text()
            if original.count(m.original) != 1:
                raise SystemExit(f"{m.name} expected a unique site for {m.original!r}")
            try:
                path.write_text(original.replace(m.original, m.changed))
                if m.name == "lost-key":
                    # An unchanged owner from a nonselecting pattern cannot expose a lost key.
                    check(src, features, mode + "-bare-control", "rum-stdlib", ["--exact", BARE])
                package = "rum-stdlib" if m.test.startswith(LANGUAGE) else "rum-runtime"
                check(src, features, mode + "-" + m.name, package, ["--exact", m.test], m)
            finally:
                path.write_text(original)
        panel(src, features, mode + "-restored")


if __name__ == "__main__":
    main()
