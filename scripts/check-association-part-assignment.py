#!/usr/bin/env python3
"""Falsify immediate Set[Part[...], rhs] in a disposable workspace.

Each mutant must compile and fail exactly its designated assertion. The
silent no-op must also pass a return-value-only control. Restore the source
after each run and repeat both complete panels in both feature modes.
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
FINISH = "definitions/part_assignment.rs"
PLAN = "definitions/part_assignment/plan.rs"
REBUILD = "definitions/part_assignment/rebuild.rs"
PREPARE = "vm/prepared/assignments.rs"
SET_PART = "Work::SetPart(owner, selectors.to_vec().into(), route, rhs)"
LANGUAGE = "tests::associations::part_assignment::"
RUNTIME = "runtime::tests::association_write_index::part_assignment::"
RHS_ONLY = LANGUAGE + "assignment_returns_the_immediate_rhs"
PUBLICATION = "if take_positional_part_assignment_failure(&owner) {"
EVALUATED = "let named = admission.is_some_and(|a| a.named);"


class Mutant(NamedTuple):
    name: str
    path: str
    changes: list[tuple[str, str]]
    test: str
    reason: str
    left: object
    right: object


MUTANTS = [
    Mutant("unchanged", FINISH, [(EVALUATED,
           "if admission.is_some() && matches!(selectors.as_slice(),"
           " [Expr::Atom(Atom::Integer(_))]) { return Ok(rhs); }\n" + EVALUATED)],
           LANGUAGE + "assignment_changes_the_stored_owner", "a",
           'Association[Rule["k", 0], Rule["j", 1]]',
           'Association[Rule["k", 9], Rule["j", 1]]'),
    Mutant("wrong-slot", PLAN, [
           ("normalize_structural_arg_position(position, entries.len())",
            "normalize_structural_arg_position(position.saturating_abs(), entries.len())")],
           LANGUAGE + "negative_position_counts_from_the_back",
           'a=<|"k"->0,"j"->1|>;{a[[-1]]=9,a}',
           'List[9, Association[Rule["k", 9], Rule["j", 1]]]',
           'List[9, Association[Rule["k", 0], Rule["j", 9]]]'),
    Mutant("drop-rule", REBUILD, [
           ("child = Expr::call_shared(head.clone(), SharedArgs::new(pair));",
            "let _ = head; child = pair.remove(1);")],
           LANGUAGE + "positional_replacement_keeps_the_rule",
           "a=<|k:>Print[7]|>; a[[1]]=4; a", "Association[4]", "Association[Rule[k, 4]]"),
    Mutant("integer-key", PLAN, [
           ("if let Some(key) = selector_key(selector)", "if let Some(key) = selector_key(selector)"
            ".or_else(|| expr_as_signed_isize(selector).map(|_| selector))")],
           LANGUAGE + "integer_key_is_independent_of_slot",
           "a=<|2->20,1->10|>;{a[[1]],a[[Key[1]]],a[[1]]=9,a}",
           "List[20, 10, 9, Association[Rule[2, 20], Rule[1, 9]]]",
           "List[20, 10, 9, Association[Rule[2, 9], Rule[1, 10]]]"),
    # Smuggle the pre-callback own value across the selector waits alongside
    # the RHS. The stale and current trees both accept the exact same path.
    Mutant("stale-owner", PREPARE, [
           (SET_PART, SET_PART.replace("route, rhs)", 'route, Expr::call(system_expr("List"),'
                                       ' vec![rhs,s.definitions[&owner].own_value.clone().unwrap()]))')),
           ("Work::SetPart(owner, raw, route, rhs) => {",
            "Work::SetPart(owner, raw, route, pair) => {"
            " let Expr::Call { args: saved, .. } = pair else { panic!() };"
            " let rhs = saved[0].clone();"
            " s.definitions.entry(owner).or_default().own_value = Some(saved[1].clone());")],
           LANGUAGE + "owners::the_last_selector_can_rebind_the_root", "a",
           "Association[Rule[k, List[1, 9]]]", "Association[Rule[j, List[4, 9]]]"),
    Mutant("partial-ancestor", FINISH, [(PUBLICATION, PUBLICATION +
           " if let Some(Expr::Call { args,.. }) ="
           " self.definitions.get_mut(&owner).unwrap().own_value.as_mut() { args.make_mut().pop(); }")],
           RUNTIME + "failed_publication_keeps_the_original_ancestor",
           "interrupted write changed an ancestor", "Association[]", "Association[Rule[1, List[2]]]"),
    Mutant("duplicate-selector", PREPARE, [
           (SET_PART + ");\n                self.selectors(selectors);",
            SET_PART + ");\n                self.selectors(selectors);"
            " self.work.push(Work::Discard); self.eval(selectors[0].clone());")],
           LANGUAGE + "owners::callbacks_are_prepared_once_in_order",
           'a=<|k->{1}|>;a[[(Print["one"];1),(Print["two"];1)]]=(Print["rhs"];5)',
           ["rhs", "one", "one", "two"], ["rhs", "one", "two"]),
    Mutant("stale-cache", FINISH, [
           ("self.bump_evaluation_epoch_for_symbol(&owner);",
            "self.evaluation_epoch += 1;")],
           RUNTIME + "publication_invalidates_the_owner_and_separates_lookup_indices",
           "stale symbol proof after Part publication", True, False),
]


def check(src, features, label, prefix, mutant=None):
    work = src.parent
    log = work / (label + ".log")
    package = "rum-runtime" if prefix == RUNTIME else "rum-stdlib"
    filters = [prefix] if not mutant else ["--exact", mutant.test]
    if prefix == RHS_ONLY:
        filters = ["--exact", RHS_ONLY]
    cmd = [sys.executable, "scripts/run-bounded.py", "--timeout", "900", "--",
           "cargo", "+1.85.0", "test", "--offline", "--frozen", "-j4", *features,
           "-p", package, "--lib", "--", "--nocapture", "--test-threads=1", *filters]
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"), TMPDIR=str(work / "tmp"),
               CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0")
    with log.open("w") as output:
        code = subprocess.run(cmd, cwd=src, env=env, stdout=output,
                              stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL).returncode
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
            tests.append(RHS_ONLY)
        if code or "test result: ok." not in text or not all(t + " ... ok" in text for t in tests):
            raise SystemExit(f"{label} missing clean witnesses, inspect {log}")
        print(label, next(s for s in text.splitlines() if s.startswith("test result:")), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    workspace = runpy.run_path(str(Path(__file__).with_name("check-settled-selections.py")))["workspace"]
    src = workspace(parser.parse_args().work_dir.resolve())
    for mode, features in [("default", []), ("no-default", ["--no-default-features"])]:
        check(src, features, f"{mode}-before-language", LANGUAGE)
        check(src, features, f"{mode}-before-runtime", RUNTIME)
        for m in MUTANTS:
            path = src / KERNEL / m.path
            saved = changed = path.read_text()
            for old, new in m.changes:
                if changed.count(old) != 1:
                    raise SystemExit(f"{m.name} expected a unique site for {old!r}")
                changed = changed.replace(old, new)
            try:
                path.write_text(changed)
                if m.name == "unchanged":
                    check(src, features, mode + "-rhs-only", RHS_ONLY)
                prefix = RUNTIME if m.test.startswith(RUNTIME) else LANGUAGE
                check(src, features, mode + "-" + m.name, prefix, m)
            finally:
                path.write_text(saved)
        check(src, features, f"{mode}-restored-language", LANGUAGE)
        check(src, features, f"{mode}-restored-runtime", RUNTIME)
    print("association Part controls passed in both configurations")


if __name__ == "__main__":
    main()
