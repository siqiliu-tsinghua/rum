#!/usr/bin/env python3
"""Exercise six independent ReleaseHold mistakes in a fresh scratch workspace.

Each negative run must compile, run exactly its witness and fail on that
witness's specific observation. Run the entire language and host panels
before the mutations and after restoration in both feature configurations.
"""
import argparse
import os
from pathlib import Path
import runpy
import subprocess
import sys
from typing import NamedTuple


KERNEL = Path("crates/rum-runtime/src/runtime")
WALK = "hold_thread/release.rs"
TAIL = "vm/machine/settled/release.rs"
SINGLE = "budget.copy(only)?"
REBUILD = "Some(expr) => Action::Evaluate(expr),"
LANGUAGE = "tests::release_hold::release_hold_"
HOST = "release_hold_"


class Mutant(NamedTuple):
    name: str
    path: str
    old: str
    new: str
    test: str
    reason: str
    left: str
    right: str


MUTANTS = [
    Mutant("hold-all", "builtin_catalog/scoping.rs",
           'BuiltinSpec::ordinary(\n        "ReleaseHold",',
           'BuiltinSpec::ordinary_with_hold(\n        "ReleaseHold",',
           LANGUAGE + "prepares_normally", "Attributes[ReleaseHold]",
           '"List[HoldAll, Protected]"', '"List[Protected]"'),
    Mutant("root-only", WALK,
           "if !expr_as_symbol(head).is_some_and(release_wrapper) && !opaque(head)",
           "if false && !expr_as_symbol(head).is_some_and(release_wrapper) && !opaque(head)",
           LANGUAGE + "below_the_root", "ReleaseHold[f[Hold[1+2]]]",
           '"f[Hold[Plus[1, 2]]]"', '"f[3]"'),
    Mutant("peel-again", WALK, SINGLE,
           f"self.replacement(budget, only)?.unwrap_or({SINGLE})",
           LANGUAGE + "stops_at_each_cut", "ReleaseHold[Hold[Hold[1+1]]]",
           '"2"', '"Hold[Plus[1, 1]]"'),
    Mutant("force-child", WALK, SINGLE,
           f'Expr::call(system_expr("Evaluate"), vec![{SINGLE}])',
           LANGUAGE + "respects_the_parent",
           "SetAttributes[h,HoldAll];ReleaseHold[h[Hold[1+1]]]",
           '"h[2]"', '"h[Plus[1, 1]]"'),
    Mutant("skip-tail", TAIL, REBUILD,
           "Some(_) => Action::Ready(body.clone()),",
           HOST + "reaches_both_waits", "prompt two in Success", "None", 'Some("two")'),
    Mutant("repeat-body", TAIL, REBUILD,
           'Some(expr) => Action::Evaluate(Expr::call(crate::runtime::system_expr("CompoundExpression"),'
           ' vec![expr.clone(), expr])),',
           HOST + "runs_the_body_once", "effects before 17", '["once", "once"]', '["once"]'),
]


def check(src, features, label, prefix, mutant=None):
    work = src.parent
    log = work / (label + ".log")
    target = (["-p", "rum-host", "--test", "release_hold"] if prefix == HOST
              else ["-p", "rum-stdlib", "--lib"])
    filters = ["--exact", mutant.test] if mutant else [prefix]
    cmd = [sys.executable, "scripts/run-bounded.py", "--timeout", "900", "--",
           "cargo", "+1.85.0", "test", "--offline", "--frozen", "-j4", *features,
           *target, "--", "--nocapture", "--test-threads=1", *filters]
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"), TMPDIR=str(work / "tmp"),
               CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0")
    with log.open("w") as output:
        code = subprocess.run(cmd, cwd=src, env=env, stdout=output,
                              stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL).returncode
    text = log.read_text()
    if mutant:
        evidence = [f"thread '{mutant.test}' panicked", "assertion `left == right` failed: " + mutant.reason,
                    "left: " + mutant.left + "\n", "right: " + mutant.right + "\n",
                    "test result: FAILED. 0 passed; 1 failed;"]
        if code != 101 or not all(part in text for part in evidence):
            raise SystemExit(f"{label} missed its designated failure, inspect {log}")
        print(label, "rejected", mutant.test, mutant.reason,
              mutant.left, "!=", mutant.right, flush=True)
    else:
        witnesses = [m.test for m in MUTANTS if m.test.startswith(prefix)]
        if code or "test result: ok." not in text or not all(t + " ... ok" in text for t in witnesses):
            raise SystemExit(f"{label} missing clean witnesses, inspect {log}")
        print(label, next(s for s in text.splitlines() if s.startswith("test result:")), flush=True)


def change(text, old, new):
    if text.count(old) != 1:
        raise SystemExit(f"expected a unique site for {old!r}")
    return text.replace(old, new)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    # Share the isolated source-copy convention with the Q2 controls.
    workspace = runpy.run_path(str(Path(__file__).with_name("check-settled-selections.py")))["workspace"]
    src = workspace(parser.parse_args().work_dir.resolve())

    for mode, features in [("default", []), ("no-default", ["--no-default-features"])]:
        check(src, features, mode + "-before-language", LANGUAGE)
        check(src, features, mode + "-before-host", HOST)
        for m in MUTANTS:
            path = src / KERNEL / m.path
            saved = path.read_text()
            changed = change(saved, m.old, m.new)
            if m.name == "hold-all":
                changed = change(changed, "        builtin_release_hold,",
                                 "        HoldAttribute::HoldAll,\n        builtin_release_hold,")
            try:
                path.write_text(changed)
                prefix = HOST if m.test.startswith(HOST) else LANGUAGE
                check(src, features, mode + "-" + m.name, prefix, m)
            finally:
                path.write_text(saved)
        check(src, features, mode + "-restored-language", LANGUAGE)
        check(src, features, mode + "-restored-host", HOST)


if __name__ == "__main__":
    main()
