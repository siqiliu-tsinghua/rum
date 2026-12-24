#!/usr/bin/env python3
"""Falsify held Association updates in a disposable copy in both feature modes.

The return-only check must miss a lost key. Each designated observer must
reject the compiled mutant for its exact reason. Run both full panels before
mutation and again after restoring the original source.
"""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
from typing import NamedTuple


KERNEL = Path("crates/rum-runtime/src/runtime")
LANGUAGE = "tests::associations::held_update::"
RUNTIME = "runtime::tests::association_write_index::held_update::"
RESULT_ONLY = LANGUAGE + "positional_result_alone"
OPERATION = "definitions/definition_updates/operation.rs"
PART = "definitions/part_assignment/"
SELECT = "if let Some((_, selectors)) = target {\n                    self.selectors(selectors);"
RESUME = "SuspendedHeldUpdateTarget::Association(part) => {"
TAKE = "take(values, self.base, n)?"


class Mutant(NamedTuple):
    name: str
    path: str
    old: str
    new: str
    test: str
    reason: str
    left: object
    right: object


MUTANTS = [
    Mutant("drop-key", PART + "rebuild.rs",
           "child = Expr::call_shared(head.clone(), SharedArgs::new(pair));",
           "let _ = head; child = pair.remove(1);",
           LANGUAGE + "positional_owner_retains_key", "a",
           "Association[10]", 'Association[Rule["k", 10]]'),
    Mutant("malformed-group", PART + "held/groups.rs",
           "value = Expr::call_shared(head.clone(), SharedArgs::new(pair));",
           "let _ = head; value = pair.remove(1);",
           LANGUAGE + "bulk::positional_group_preserves_both_rules",
           "a=<|x->1,y->2|>;a[[{1,2}]]+=9;a",
           "Association[10, 11]", "Association[Rule[x, 10], Rule[y, 11]]"),
    Mutant("postfix-result", OPERATION,
           "matches!(self, Self::Increment | Self::Decrement)",
           "matches!(self, Self::Decrement)",
           LANGUAGE + "postfix_returns_selection_before_increment",
           "a=<|x->1,y->5|>;a[[-1]]++", "6", "5"),
    Mutant("repeat-selector", "vm/prepared/mod.rs", SELECT,
           SELECT + " self.work.push(Work::Discard); self.eval(selectors[0].clone());",
           LANGUAGE + "callbacks::selector_order_is_observable_independently_of_the_result",
           'a=<|k->{4}|>;a[[(Print["one"];1),(Print["two"];1)]]+=(Print["rhs"];3)',
           ["rhs", "one", "one", "two"], ["rhs", "one", "two"]),
    Mutant("repeat-delayed", OPERATION,
           "Self::Increment | Self::Decrement | Self::AppendTo | Self::PrependTo",
           "Self::Decrement | Self::AppendTo | Self::PrependTo",
           LANGUAGE + "callbacks::postfix_reads_a_delayed_value_once",
           "a=<|k:>(Print[1];4)|>;a[[1]]++", ["1", "1"], ["1"]),
    Mutant("lost-vm-selector", "vm/prepared/assignments.rs",
           f"EvaluatedPartSelectors::from_evaluated({TAKE})",
           "EvaluatedPartSelectors::from_evaluated({ let mut steps = " + TAKE +
           "; steps[0] = Expr::small_integer(1); steps })",
           LANGUAGE + "resume::vm_resumes_the_exact_evaluated_selector",
           'a=<|x->1,y->2|>;a[[(InputString["index"];2)]]+=4;a',
           "Association[Rule[x, 5], Rule[y, 2]]", "Association[Rule[x, 1], Rule[y, 6]]"),
    Mutant("lost-frozen-store", "definitions/definition_updates.rs", RESUME,
           RESUME + " if !part.delayed { return Ok(updated); }",
           RUNTIME + "direct_selector_and_update_resume_without_reselecting",
           "resumed owner", "Association[Rule[5, 5], Rule[6, 6]]",
           "Association[Rule[3, 3], Rule[4, 9]]"),
    Mutant("rebound-index", PART + "held/direct.rs",
           "!SharedArgs::ptr_eq(old, args)", "!SharedArgs::ptr_eq(old, old)",
           RUNTIME + "indexed::updating_a_rebound_wide_owner_uses_the_selected_snapshot",
           "captured owner", 'Missing["KeyAbsent", 1]', "1"),
]


def check(src, features, label, prefix, mutant=None):
    work = src.parent
    log = work / (label + ".log")
    package = "rum-runtime" if prefix == RUNTIME else "rum-stdlib"
    filters = [prefix] if not mutant else ["--exact", mutant.test]
    if prefix == RESULT_ONLY:
        filters = ["--exact", RESULT_ONLY]
    cmd = [sys.executable, "scripts/run-bounded.py", "--timeout", "900", "--",
           "cargo", "+1.85.0", "test", "--locked", "--offline", "--frozen",
           "-j4", *features, "-p", package, "--lib", "--", "--nocapture",
           "--test-threads=1", *filters]
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"), TMPDIR=str(work / "tmp"),
               CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0")
    with log.open("w") as out:
        code = subprocess.run(cmd, cwd=src, env=env, stdout=out, stderr=subprocess.STDOUT,
                              stdin=subprocess.DEVNULL).returncode
    text = log.read_text()
    if mutant:
        left, right = json.dumps(mutant.left), json.dumps(mutant.right)
        evidence = [f"thread '{mutant.test}' panicked",
                    f"assertion `left == right` failed: {mutant.reason}\n  left: {left}\n right: {right}\n",
                    "test result: FAILED. 0 passed; 1 failed;"]
        if code != 101 or not all(part in text for part in evidence):
            raise SystemExit(f"{label} missed its designated failure, inspect {log}")
        print(label, "rejected", mutant.test, mutant.reason, left, "!=", right, flush=True)
    else:
        tests = [m.test for m in MUTANTS if m.test.startswith(prefix)]
        if prefix != RUNTIME:
            tests.append(RESULT_ONLY)
        if code or "test result: ok." not in text or not all(t + " ... ok" in text for t in tests):
            raise SystemExit(f"{label} missing clean witnesses, inspect {log}")
        print(label, next(s for s in text.splitlines() if s.startswith("test result:")), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    workspace = runpy.run_path(str(Path(__file__).with_name("check-settled-selections.py")))["workspace"]
    src = workspace(parser.parse_args().work_dir.resolve())
    for mode, features in [("default", []), ("no-default", ["--no-default-features"])]:
        check(src, features, mode + "-before-language", LANGUAGE)
        check(src, features, mode + "-before-runtime", RUNTIME)
        for m in MUTANTS:
            path = src / KERNEL / m.path
            saved = path.read_text()
            if saved.count(m.old) != 1:
                raise SystemExit(f"{m.name} expected a unique site for {m.old!r}")
            try:
                path.write_text(saved.replace(m.old, m.new))
                if m.name == "drop-key":
                    check(src, features, mode + "-result-only", RESULT_ONLY)
                prefix = RUNTIME if m.test.startswith(RUNTIME) else LANGUAGE
                check(src, features, mode + "-" + m.name, prefix, m)
            finally:
                path.write_text(saved)
        check(src, features, mode + "-restored-language", LANGUAGE)
        check(src, features, mode + "-restored-runtime", RUNTIME)


if __name__ == "__main__":
    main()
