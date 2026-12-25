#!/usr/bin/env python3
"""Falsify ReplaceAt value selection, ordered edits, resumption and accounting.

Use a new --work-dir. Mutate only a disposable workspace. Require the exact
observer, assertion and values, then verify the restored panel in each mode.
"""
import argparse
import os
from pathlib import Path
import runpy
import struct
import subprocess
import sys
from typing import NamedTuple


ROOT = Path("crates/rum-runtime/src/runtime")
REPLACE = ROOT / "kernel_data/structure_data/replace"
VALUE = REPLACE / "replace_at/value.rs"
POSITIONS = REPLACE / "positions/replace_at.rs"
LANG = "tests::associations::replace_at::"
NATIVE = "runtime::tests::structure_data::replace_at_association::"
CAPACITY = ("runtime::vm::reconstruct::rewrite::scan::tests::"
            "replace_at_pending_positions_charge_outer_and_inner_capacity")
CONTROL = LANG + "nonmatching_rules_and_missing_paths_skip_writeback"
MIXED = ("tests::incidental_structure_ops_replace::"
         "replaceat_supports_sequential_paths_all_and_keyed_positions")
GENERIC = ("runtime::tests::structure_data::replace::"
           "replaceat_supports_exact_positions_operator_form_and_rule_lists")


class Mutation(NamedTuple):
    name: str
    file: Path
    original: str
    changed: str
    test: str
    reason: str
    left: str
    right: str


MUTATIONS = [
    Mutation("lost-key", VALUE, "if association {", "if association && false {",
             LANG + "signed_positions_keep_the_owner",
             'whole result for ReplaceAt[<|"k"->1,"j"->2|>, _->9, 1]',
             r'"Association[9, Rule[\"j\", 2]]"',
             r'"Association[Rule[\"k\", 9], Rule[\"j\", 2]]"'),
    Mutation("exposed-rule", VALUE,
             "let value = if rules.is_some() {", "let value = if false {",
             LANG + "rules_match_values_in_insertion_order",
             "whole result for ReplaceAt[<|z->1,a:>2,z->3|>, n_Integer:>hit[n], All]",
             '"Association[Rule[z, 3], RuleDelayed[a, 2]]"',
             '"Association[Rule[z, hit[3]], RuleDelayed[a, hit[2]]]"'),
    Mutation("visit-order", POSITIONS,
             "Ok(Some(plan.paths))", "plan.paths.reverse(); Ok(Some(plan.paths))",
             LANG + "callbacks::reverse_span_checks_guards_in_visit_order",
             "callback order for ReplaceAt[<|a->1,b->2,c->3|>,"
             "n_Integer:>(win[n]/;(Print[n];True)),Span[-1,1,-1]]",
             '["1", "2", "3"]', '["3", "2", "1"]'),
    Mutation("forced-immediate", VALUE,
             "expr = descend(&mut budget, &mut parents, head, args, 1)?;",
             'let _ = head; let head = SharedExpr::new(system_expr("Rule")); '
             "expr = descend(&mut budget, &mut parents, head, args, 1)?;",
             LANG + "callbacks::touched_delay_is_preserved_for_ordinal_and_key",
             "whole result for ReplaceAt[<|a:>1,b:>2|>, _->9, 1]",
             '"Association[Rule[a, 9], RuleDelayed[b, 2]]"',
             '"Association[RuleDelayed[a, 9], RuleDelayed[b, 2]]"'),
    Mutation("dedup", POSITIONS,
             "Ok(Some(plan.paths))", "plan.paths.dedup(); Ok(Some(plan.paths))",
             LANG + "positions_are_planned_once_and_revisited_on_the_current_value",
             "whole result for ReplaceAt[<|a->1,b->2|>, {1->2,2->3}, {{1},{Key[a]}}]",
             '"Association[Rule[a, 2], Rule[b, 2]]"', '"Association[Rule[a, 3], Rule[b, 2]]"'),
    Mutation("new-owner", VALUE,
             'else if is_system_symbol_name(head, "Association") {',
             'else if is_system_symbol_name(head, "Association") && false {',
             LANG + "changed_heads_and_ancestors_use_current_value_slots",
             "whole result for ReplaceAt[f[a->1,b->2],{f->Association,_->9},{{0},{1}}]",
             '"Association[9, Rule[b, 2]]"', '"Association[Rule[a, 9], Rule[b, 2]]"'),
    Mutation("changed-head", POSITIONS, "d > choice.depth", "d >= choice.depth",
             LANG + "changed_heads_and_ancestors_use_current_value_slots",
             "whole result for ReplaceAt[<|a->1,b->2|>,{Association->f,_->9},{{0},{1}}]",
             '"f[Rule[a, 9], Rule[b, 2]]"', '"f[9, Rule[b, 2]]"'),
    Mutation("rescan", POSITIONS, "choice.flat && stable",
             "choice.flat && stable && self.edits.is_empty()",
             NATIVE + "storage::a_shorter_edit_elsewhere_does_not_rescan_every_key_for_all",
             "reused validation for {{1},{2,2,All}}", "None", "Some(Atom(Integer(Small(1))))"),
    Mutation("stale-owner", POSITIONS,
             'stable && (branch.association || !is_system_symbol_name(head, "Association"))',
             'stable',
             LANG + "repairing_a_held_bundle_can_redirect_a_later_path",
             "whole result for ReplaceAt[Hold[Association[{{{bad}}},b-><|x->1,y->h[r->w]|>]],"
             "{bad->(a->2), _->9},{{1,1,1,1,1},{1,2,2,1}}]",
             '"Hold[Association[Rule[a, 2], Rule[b, Association[Rule[x, 1], Rule[y, h[Rule[r, 9]]]]]]]"',
             '"Hold[Association[Rule[a, 2], Rule[b, Association[Rule[x, 1], Rule[y, h[9]]]]]]"'),
    Mutation("frozen-index", REPLACE / "replace_at.rs", ".get(state.index)", ".get(0)",
             NATIVE + "native_and_vm_resume_setup_and_repeated_guards_in_order",
             "resumed values", '"Association[Rule[a, 1], RuleDelayed[b, hit[1]]]"',
             '"Association[Rule[a, hit[1]], RuleDelayed[b, hit[3]]]"'),
    Mutation("unbilled-copy", VALUE,
             "let mut detached = budget.arguments(args.len())?;",
             "let mut detached = Vec::with_capacity(args.len());",
             NATIVE + "storage::shared_spines_and_position_buffers_respect_limits",
             "shared spine budget", "None", "Some(3)"),
    Mutation("pending-path", ROOT / "vm/reconstruct/rewrite/scan.rs",
             "visit_vm_capacity(p.capacity(),", "visit_vm_capacity(p.len(),",
             CAPACITY, "pending path capacity", "0", str(20 * struct.calcsize("P"))),
]


def check(src, features, label, package, filters, mutation=None):
    work = src.parent
    log = work / (label + ".log")
    cmd = [sys.executable, "scripts/run-bounded.py", "--timeout", "900", "--",
           "cargo", "+1.85.0", "test", "--locked", "--offline", "--frozen", "-j4",
           *features, "-p", package, "--lib", "--", "--nocapture", "--test-threads=1",
           *filters]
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
        names = [CONTROL, MIXED, GENERIC, *(m.test for m in MUTATIONS)]
        witnesses = [name for name in names if any(name.startswith(f) for f in filters)]
        if code or not witnesses or "test result: ok." not in body or not all(
                f"test {name} ... ok" in body for name in witnesses):
            raise SystemExit(f"{label} missing clean witnesses, inspect {log}")
        print(label, next(s for s in body.splitlines() if s.startswith("test result:")), flush=True)


def panel(src, features, label):
    check(src, features, label + "-language", "rum-stdlib", [LANG, MIXED])
    check(src, features, label + "-runtime", "rum-runtime", [NATIVE, CAPACITY, GENERIC])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    workspace = runpy.run_path(str(Path(__file__).with_name("check-settled-selections.py")))["workspace"]
    src = workspace(parser.parse_args().work_dir.resolve())
    for mode, features in [("default", []), ("no-default", ["--no-default-features"])]:
        panel(src, features, mode + "-before")
        for m in MUTATIONS:
            path = src / m.file
            original = path.read_text()
            if original.count(m.original) != 1:
                raise SystemExit(f"{m.name} expected a unique site for {m.original!r}")
            try:
                path.write_text(original.replace(m.original, m.changed))
                if m.name == "lost-key":
                    # A missing or nonmatching part cannot observe a corrupt write.
                    check(src, features, mode + "-control", "rum-stdlib", ["--exact", CONTROL])
                package = "rum-stdlib" if m.test.startswith(LANG) else "rum-runtime"
                check(src, features, mode + "-" + m.name, package, ["--exact", m.test], m)
            finally:
                path.write_text(original)
        panel(src, features, mode + "-restored")


if __name__ == "__main__":
    main()
