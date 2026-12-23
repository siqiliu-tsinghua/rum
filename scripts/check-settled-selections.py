#!/usr/bin/env python3
"""Falsify selector-completion invariants in an isolated workspace copy.

Run with --work-dir pointing to a new scratch directory. Keep every child
log, fail on a compile error or a different assertion, and rerun the complete
selector panel after restoring the mutations. Never edit the caller's sources.
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
from typing import NamedTuple


ROOT = Path(__file__).resolve().parents[1]
VM = Path("crates/rum-runtime/src/runtime/vm")
TESTS = "oracle::fixtures::logical_profile::settled::"
FINISH = "if TRACKED && self.settled_root(s, &result) {"
PACK = 'let keep = |v: &&Expr| !list || !is_system_symbol_name(v, "Nothing");'
WAKE = "let _stack = super::resources::StackEntry::enter();"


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
    Mutant("producer", "machine/settled/producer.rs",
           "*slot = Selection::Failed;", "*slot = Selection::Ordinary;",
           "witnesses::settled_selection_hidden_dispatch",
           "First dispatch, trace=false Off[First::nofirst]",
           "[3, 3, 0, 0, 0, 0, 0, 0, 0, 0]", "[1, 1, 0, 0, 0, 0, 0, 0, 0, 0]"),
    Mutant("wrapper", "guest/mod.rs", FINISH,
           "if TRACKED { super::machine::settled::discard(&mut self.state, self.values.len()); }\n" + FINISH,
           "witnesses::settled_selection_wrapper_capture",
           'EvaluationData[Quiet[{1}[[3]]],"Messages"]', '"List[Part::partw]"', '"List[]"'),
    Mutant("list", "machine/settled/mod.rs", PACK,
           "if list { records.retain(|m| m.place.live(usize::MAX, from)); return; }\n" + PACK,
           "witnesses::settled_selection_two_list_positions",
           "{Quiet[{1}[[3]]],{1}[[3]]}",
           '["Part::partw", "Part::partw", "Part::partw"]', '["Part::partw"]'),
    Mutant("resume", "machine.rs", WAKE,
           "if let Some(state) = &mut self.state { state.settled = None; }\n" + WAKE,
           "lifecycle::settled_selection_resume",
           '{Quiet[{1}[[3]]],(Print[7];InputString["go"])} Waiting',
           '["partw"]', '[]'),
    Mutant("preparation", "machine/settled/dependencies/inputs.rs",
           "prepared = false;", "prepared = true;",
           "preparation::settled_selection_earlier_argument",
           "Quiet[Part[{{1}},idx,(idx=1;1)]]",
           '"Part[List[List[1]], idx, 1]"', '"1"'),
    Mutant("selector-filter", "bytecode/feedback.rs",
           "self.program.may_select = true;", "self.program.may_select = false;",
           "preparation::settled_selection_earlier_argument",
           "g=0;f[a_]/;(g=g+1;False):=1;{Quiet[Part[{{1}},f[1],(other=1;1)]],g}",
           '"List[Part[List[List[1]], f[1], 1], 3]"', '"List[Part[List[List[1]], f[1], 1], 1]"'),
    Mutant("guard", "machine/settled/dependencies/guards.rs",
           "if now != watch.decisions {", "if now == watch.decisions {",
           "preparation::settled_selection_earlier_argument",
           "g=False;f[a_]/;If[g,True,(g=True;False)]:=1;Quiet[Part[{{1}},f[1],(g=False;1)]]",
           '"Part[List[List[1]], f[1], 1]"', '"1"'),
    Mutant("global", "guest/mod.rs", FINISH, "if TRACKED {",
           "witnesses::settled_selection_sibling_definition",
           "{Quiet[{1}[[idx]]],idx=1}", '"List[Part[List[1], idx], 1]"', '"List[1, 1]"'),
]


def workspace(work):
    work.mkdir(parents=True)
    src = work / "src"
    src.mkdir()
    (work / "tmp").mkdir()
    for path in ROOT.iterdir():
        if path.is_file() and not path.name.startswith("."):
            shutil.copy2(path, src / path.name)
    for folder in ("crates", "docs", "scripts", "tools"):
        shutil.copytree(ROOT / folder, src / folder,
                        ignore=shutil.ignore_patterns("target", "__pycache__"))
    return src


def check(src, features, label, mutant=None):
    work = src.parent
    log = work / (label + ".log")
    filters = (["--exact", TESTS + mutant.test] if mutant else ["settled_selection"])
    cmd = [sys.executable, "scripts/run-bounded.py", "--timeout", "900", "--",
           "cargo", "+1.85.0", "test", "--frozen", "--offline", "-j4", "-p", "rum-stdlib",
           *features, "--test", "suspension_oracle", "--", "--nocapture",
           "--test-threads=1", *filters]
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"), TMPDIR=str(work / "tmp"),
               CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0")
    env.pop("RUM_ORACLE_PROFILE_CHILD", None)
    with log.open("w") as out:
        code = subprocess.run(cmd, cwd=src, env=env, stdout=out,
                              stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL).returncode
    body = log.read_text()
    if mutant:
        required = [TESTS + mutant.test, "assertion \x60left == right\x60 failed: " + mutant.reason,
                    "left: " + mutant.left + "\n", "right: " + mutant.right + "\n",
                    "test result: FAILED. 0 passed; 1 failed;"]
        if code != 101 or not all(item in body for item in required):
            raise SystemExit(f"{label} failed to expose the designated error, inspect {log}")
        print(label, "rejected", *required[1:4], sep="\n", flush=True)
    else:
        if code or "test result: ok." not in body or not all(TESTS + m.test in body for m in MUTANTS):
            raise SystemExit(f"{label} did not run the clean witnesses successfully, inspect {log}")
        print(label, next(line for line in body.splitlines() if line.startswith("test result:")), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    src = workspace(parser.parse_args().work_dir.resolve())
    for label, features in [("default", []), ("no-default", ["--no-default-features"])]:
        check(src, features, label + "-before")
        for mutant in MUTANTS:
            path = src / VM / mutant.path
            saved = path.read_text()
            if saved.count(mutant.old) != 1:
                raise SystemExit(f"expected one mutation site in {path} for {mutant.name}")
            try:
                path.write_text(saved.replace(mutant.old, mutant.new))
                check(src, features, label + "-" + mutant.name, mutant)
            finally:
                path.write_text(saved)
        check(src, features, label + "-restored")


if __name__ == "__main__":
    main()
