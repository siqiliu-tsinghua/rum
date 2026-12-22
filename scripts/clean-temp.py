#!/usr/bin/env python3
"""clean-temp.py — post-commit disk cleanup.

Default is a dry-run; --apply performs the deletions. The workspace
`./target` is kept entirely (user ruling 2026-11-07): the disk blowup came
from .temp, not from target, which is large but bounded.

Standard (repaired 2026-12-05; supersedes the brief-era rules)
--------------------------------------------------------------
Identification. Every entry under .temp and every directory under
.temp/director is classified; nothing is silently skipped:

  * evidence  — named by docs/dev/preserved-evidence.txt. Entries are
    `brief-NNN`, `gate-NNN`, `gate-cNNN`, or `path:<relative path under
    .temp>`. A listed entry whose path is missing is a hard failure, in the
    dry-run too (ruling 858): an evidence loss cannot pass silently.
  * live      — the active line's roots (.temp/vm-*), the probe build cache
    (.temp/probe/), the log archive (.temp/logs/), .temp/director/gate-state/
    and every file (all files are records).
  * cache     — a directory named `target` or `target-*` (Cargo output;
    regenerable). Only these are ever deleted.
  * scratch   — the recognised closed-line working roots listed below. Only
    their `target*` caches are deleted; their records and root files stay.
  * campaign  — the 2026-11-26/28 campaign re-grounding roots (cm4-*, g15-*,
    director 812-*, r4*, campaign-*, switch-*, live-lib-*, c51-*, gate-c*)
    that the preservation register does not list. These are reported as
    RULING and never touched until the user adjudicates them: ruling 858
    made the campaign's raw evidence sealed until its final gate, and the
    2026-11-30 overhaul retired the process without holding that gate.
    The user retired the existing family on 2026-12-05 (option C: 130
    entries, 137.98 GiB deleted; the register records it); the pattern
    stays as a net, so a reappearing root is reported as RULING again.
  * other     — any other directory is reported as RULING (size when
    above REPORT_MIN), never deleted.

Adjudication. Deletion is allowlist-based: a `target*` cache outside an
evidence or live root. Age alone never authorises deleting a directory
that may hold records — the c154 run deleted 508.8 GiB of campaign evidence
under the old "old brief subdir" rule, and that rule is gone.

Preconditions enforced before --apply (dry-run only warns):
  * git work tree clean;
  * HEAD == upstream;
  * no scripts/dispatch-worker.sh, cargo or rustc process running.

Port-line receipts (added 2026-12-14, after the P8 gate filled /home):
  * port — under .temp/vm-*/port: a gate receipt P<n>-g<m> or a worker
    dispatch impl-p<n>. The newest KEEP_GATE_RUNS gate receipts and the
    newest worker dispatch are kept whole. An older receipt that carries a
    verdict (.done or .failed) loses only its regenerable rehearsal copies
    (plain/, sim/, target-plain/, target-sim/); log/, id/, repair/ and the
    verdict files stay. An older delivered worker tree (p<n>.patch or
    report.md) loses probe/, bench-base/, bench-new/ and Cargo caches.
    A receipt with no verdict — a running or aborted gate — is never touched.
  * free-space valve: below 120 GiB keep one gate receipt; below 60 GiB keep
    none beyond the running one.
  * --post-commit runs this plan after every commit (the mod's hook):
    the git preconditions are skipped because the commit is the trigger,
    process preconditions still apply, and a run while cargo/rustc is busy
    is skipped. The report is appended to
    .temp/logs/clean-temp-postcommit.log (2 MB rotation).
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

KEEP_BRIEF_ROOTS = 10
KEEP_GATE_DIRS = 5
KEEP_GATE_RUNS = 2
REPORT_MIN = 100 * 1024 * 1024
PRESERVE_FILE = Path(__file__).resolve().parent.parent / "docs" / "dev" / "preserved-evidence.txt"
GIB = 1024 ** 3

ROOT = Path(subprocess.run(
    ["git", "rev-parse", "--show-toplevel"],
    text=True, capture_output=True, check=True,
).stdout.strip())
TEMP = ROOT / ".temp"

CACHE_RE = re.compile(r"^target(?:-.+)?$")
BRIEF_RE = re.compile(r"brief-(\d+)")
GATE_RE = re.compile(r"gate-(\d+)")
GATE_C_RE = re.compile(r"gate-c(\d+)")
PORT_GATE_RE = re.compile(r"^P\d+-g\d+$")
WORKER_RE = re.compile(r"^impl-p\d+$")
POSTCOMMIT_LOG = TEMP / "logs" / "clean-temp-postcommit.log"

LIVE_TOP = {"probe", "logs"}
DIRECTOR_LIVE = {"gate-state"}

# Closed-line working roots: only their Cargo caches are deleted.
# Keep the two historical typed-slot roots explicit. The stage census is
# retired and the live compile controls use CARGO_TARGET_TMPDIR.
SCRATCH_TOP_RE = re.compile(
    r"^(probe-\d.*|typed-slot-(?:census|compile-controls)|stage0-guard|director-gate-.+"
    r"|suspension-oracle|hygiene|worker-fence|qcn-probe|vibe-probe"
    r"|report-selftest|perf-panel-smoke.*)$")

# Campaign-era roots the preservation register does not list (RULING).
CAMPAIGN_TOP_RE = re.compile(r"^(cm4-.+|g15-.+)$")
CAMPAIGN_DIRECTOR_RE = re.compile(
    r"^(812-.+|r4.*|campaign-.+|switch-.+|live-lib-.+|c51-.+|gate-c\d+.*)$")


def human(n: int | None) -> str:
    if n is None:
        return "unknown"
    value = float(n)
    for unit in ("B", "K", "M", "G", "T"):
        if value < 1024 or unit == "T":
            return f"{value:.0f}{unit}" if unit == "B" else f"{value:.1f}{unit}"
        value /= 1024
    return f"{value:.1f}T"


def size_of(path: Path) -> int | None:
    """du's total, parsed even when du exits nonzero.

    A permission-denied subdirectory makes du exit 1 while still printing
    the total; the old caller treated that as 0 and reported sealed 11 GiB
    roots as 0 B (2026-12-05).
    """
    result = subprocess.run(
        ["du", "-s", "--block-size=1", "--", str(path)],
        text=True, capture_output=True,
    )
    first = result.stdout.split("\t", 1)[0].strip()
    try:
        return int(first)
    except ValueError:
        return None


def git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], cwd=ROOT, text=True, capture_output=True, check=True,
    ).stdout.strip()


def pids_of(pattern: str, exact: bool = False) -> list[str]:
    flag = "-x" if exact else "-f"
    out = subprocess.run(
        ["pgrep", flag, pattern], text=True, capture_output=True,
    ).stdout
    skip = {str(os.getpid()), str(os.getppid())}
    return [pid for pid in out.split() if pid not in skip]


def process_problems() -> list[str]:
    problems: list[str] = []
    for label, pattern, exact in (
        ("dispatch", r"scripts/dispatch-worker[.]sh", False),
        ("cargo", "cargo", True),
        ("rustc", "rustc", True),
    ):
        pids = pids_of(pattern, exact)
        if pids:
            problems.append(f"{label} still running: {', '.join(pids)}")
    return problems


def preconditions() -> list[str]:
    problems: list[str] = []
    dirty = git("status", "--porcelain")
    if dirty:
        problems.append("work tree not clean:\n" + dirty)
    head = git("rev-parse", "HEAD")
    try:
        upstream = git("rev-parse", "@{u}")
    except subprocess.CalledProcessError:
        problems.append("current branch has no upstream")
    else:
        if head != upstream:
            problems.append(f"HEAD not pushed ({head[:12]} != {upstream[:12]})")
    problems.extend(process_problems())
    return problems


def brief_key(path: Path) -> tuple[int, str]:
    match = BRIEF_RE.match(path.name)
    return (int(match.group(1)) if match else -1, path.name)


def gate_number(name: str) -> int | None:
    match = GATE_RE.match(name)
    return int(match.group(1)) if match else None


def gate_c_number(name: str) -> int | None:
    match = GATE_C_RE.match(name)
    return int(match.group(1)) if match else None


def preserved_sets() -> tuple[set[int], set[int], set[int], list[str]]:
    """Registered briefs, numeric gates, campaign gates, and path entries."""
    if not PRESERVE_FILE.is_file():
        raise SystemExit(f"missing preservation list: {PRESERVE_FILE}")
    briefs: set[int] = set()
    gates: set[int] = set()
    gate_cs: set[int] = set()
    paths: list[str] = []
    for line in PRESERVE_FILE.read_text().splitlines():
        token = line.split("#", 1)[0].strip()
        if not token:
            continue
        if token.startswith("path:"):
            rel = token[len("path:"):].strip().rstrip("/")
            candidate = Path(rel)
            if not rel or candidate.is_absolute() or ".." in candidate.parts:
                raise SystemExit(
                    f"bad entry in {PRESERVE_FILE.name}: {token!r} "
                    "(path entries must be relative and stay under .temp)")
            paths.append(rel)
            continue
        match = re.fullmatch(r"(brief|gate)-(\d+)", token)
        if match is not None:
            (briefs if match.group(1) == "brief" else gates).add(int(match.group(2)))
            continue
        match = re.fullmatch(r"gate-c(\d+)", token)
        if match is not None:
            gate_cs.add(int(match.group(1)))
            continue
        raise SystemExit(
            f"bad entry in {PRESERVE_FILE.name}: {token!r} "
            "(expected brief-NNN, gate-NNN, gate-cNNN or path:<rel>)")
    return briefs, gates, gate_cs, paths


def preservation_failures(
    briefs: set[int], gates: set[int], gate_cs: set[int], paths: list[str],
) -> list[str]:
    present_briefs = {
        brief_key(entry)[0] for entry in TEMP.glob("brief-*") if entry.is_dir()
    }
    director = TEMP / "director"
    present_gates: set[int] = set()
    present_gate_cs: set[int] = set()
    if director.is_dir():
        for entry in director.glob("gate-*"):
            if not entry.is_dir():
                continue
            number = gate_number(entry.name)
            if number is not None:
                present_gates.add(number)
            c_number = gate_c_number(entry.name)
            if c_number is not None:
                present_gate_cs.add(c_number)
    missing = (
        [f"brief-{number}" for number in sorted(briefs - present_briefs)]
        + [f"gate-{number}" for number in sorted(gates - present_gates)]
        + [f"gate-c{number}" for number in sorted(gate_cs - present_gate_cs)]
        + [f"path:{rel}" for rel in paths if not (TEMP / rel).exists()]
    )
    return missing


def preserved_roots(paths: list[str]) -> list[Path]:
    return [(TEMP / rel).resolve() for rel in paths]


def is_preserved(path: Path, roots: list[Path]) -> bool:
    resolved = path.resolve()
    return any(
        resolved == root or resolved.is_relative_to(root)
        for root in roots
    )


def cache_dirs_under(root: Path) -> list[Path]:
    """Top-most `target*` directories under root; never follows symlinks."""
    found: list[Path] = []
    stack = [root]
    while stack:
        current = stack.pop()
        try:
            entries = list(current.iterdir())
        except OSError:
            continue
        for entry in entries:
            if entry.is_symlink() or not entry.is_dir():
                continue
            if CACHE_RE.match(entry.name):
                found.append(entry)
            else:
                stack.append(entry)
    return sorted(found)


def assert_deletable(path: Path, roots: list[Path]) -> None:
    resolved = path.resolve()
    temp = TEMP.resolve()
    if resolved == temp or not resolved.is_relative_to(temp):
        raise SystemExit(f"refusing to delete outside .temp: {resolved}")
    if resolved.parent == temp and resolved.name.startswith("brief-"):
        raise SystemExit(f"refusing to delete a brief root: {resolved}")
    for root in roots:
        if (resolved == root or resolved.is_relative_to(root)
                or root.is_relative_to(resolved)):
            raise SystemExit(f"refusing to delete a path overlapping sealed evidence: {resolved}")


def verdict(path: Path) -> bool:
    """A gate receipt has finished when it wrote a verdict file."""
    return (path / ".done").exists() or (path / ".failed").exists()


def gate_keep_count() -> int:
    """Free-space valve for whole gate receipt trees.

    Below 60 GiB only the running (unverdicted) receipt survives; below
    120 GiB keep the newest one; otherwise the standard two.
    """
    free = shutil.disk_usage(ROOT).free
    if free < 60 * GIB:
        return 0
    if free < 120 * GIB:
        return 1
    return KEEP_GATE_RUNS


def postcommit_log(message: str) -> None:
    """Append one line to the post-commit report; rotate at 2 MB."""
    POSTCOMMIT_LOG.parent.mkdir(parents=True, exist_ok=True)
    try:
        if POSTCOMMIT_LOG.exists() and POSTCOMMIT_LOG.stat().st_size > 2_000_000:
            POSTCOMMIT_LOG.unlink()
    except OSError:
        pass
    with POSTCOMMIT_LOG.open("a") as log:
        log.write(f"{time.strftime('%Y-%m-%dT%H:%M:%S')} {message}\n")


def plan() -> tuple[
    list[tuple[str, Path, int | None, str]], list[str], list[str], list[str]
]:
    actions: list[tuple[str, Path, int | None, str]] = []
    preserved: list[str] = []
    rulings: list[str] = []
    kept: list[str] = []
    preserved_briefs, preserved_gates, preserved_gate_cs, preserved_paths = preserved_sets()
    roots = preserved_roots(preserved_paths)

    def delete_cache_dirs(root: Path, where: str) -> None:
        for cache in cache_dirs_under(root):
            actions.append(
                ("delete", cache, size_of(cache),
                 f"Cargo target cache in {where}; records kept"),
            )

    def classify(root: Path, where: str) -> None:
        """A non-evidence, non-live directory: cache-delete or RULING."""
        delete_cache_dirs(root, where)
        kept.append(f".temp/{root.relative_to(TEMP)} (records kept)")

    # --- .temp/director ---------------------------------------------------
    director = TEMP / "director"
    if director.is_dir():
        numeric_gates: dict[int, list[Path]] = {}
        campaign_gates: list[Path] = []
        for entry in sorted(director.iterdir()):
            if not entry.is_dir() or entry.is_symlink():
                continue
            if entry.name in DIRECTOR_LIVE:
                kept.append(f".temp/director/{entry.name} ({human(size_of(entry))}) — live state")
                continue
            if is_preserved(entry, roots):
                preserved.append(f".temp/director/{entry.name} ({human(size_of(entry))})")
                continue
            c_number = gate_c_number(entry.name)
            if c_number is not None:
                if c_number in preserved_gate_cs:
                    preserved.append(
                        f".temp/director/{entry.name} ({human(size_of(entry))})")
                else:
                    campaign_gates.append(entry)
                continue
            number = gate_number(entry.name)
            if number is not None:
                if number in preserved_gates:
                    preserved.append(
                        f".temp/director/{entry.name} ({human(size_of(entry))})")
                else:
                    numeric_gates.setdefault(number, []).append(entry)
                continue
            if CAMPAIGN_DIRECTOR_RE.match(entry.name):
                rulings.append(
                    f".temp/director/{entry.name} ({human(size_of(entry))}) — "
                    "campaign-era working root, not in the preservation register")
                continue
            classify(entry, f"director/{entry.name}")
        numbers = sorted(numeric_gates)
        if len(numbers) > KEEP_GATE_DIRS:
            threshold = numbers[-KEEP_GATE_DIRS]
            for number in numbers:
                if number < threshold:
                    for entry in numeric_gates[number]:
                        delete_cache_dirs(entry, entry.name)
                        kept.append(f".temp/director/{entry.name} (receipts kept)")
                else:
                    for entry in numeric_gates[number]:
                        kept.append(
                            f".temp/director/{entry.name} ({human(size_of(entry))}) — recent gate")
        else:
            for number in numbers:
                for entry in numeric_gates[number]:
                    kept.append(
                        f".temp/director/{entry.name} ({human(size_of(entry))}) — recent gate")
        for entry in campaign_gates:
            rulings.append(
                f".temp/director/{entry.name} ({human(size_of(entry))}) — "
                "campaign gate receipt, not in the preservation register")
        kept.append(".temp/director/*.{md,json,txt,...} — every file is a record")

    # --- brief roots ------------------------------------------------------
    briefs = sorted(
        (p for p in TEMP.iterdir()
         if p.is_dir() and not p.is_symlink() and p.name.startswith("brief-")),
        key=brief_key,
    )
    for root in briefs:
        if is_preserved(root, roots):
            preserved.append(f".temp/{root.name} ({human(size_of(root))})")
            continue
        if brief_key(root)[0] in preserved_briefs:
            preserved.append(f".temp/{root.name} ({human(size_of(root))})")
            continue
        if root not in briefs[:-KEEP_BRIEF_ROOTS]:
            kept.append(f".temp/{root.name} ({human(size_of(root))}) — recent brief root")
            continue
        delete_cache_dirs(root, root.name)
        kept.append(f".temp/{root.name} (records kept)")

    # --- port line receipts ----------------------------------------------
    keep_gates = gate_keep_count()
    for line in sorted(TEMP.glob("vm-*")):
        port = line / "port"
        director_dir = port / "director"
        if not director_dir.is_dir():
            continue
        gates = sorted(
            (p for p in director_dir.iterdir()
             if p.is_dir() and not p.is_symlink() and PORT_GATE_RE.match(p.name)),
            key=lambda p: p.stat().st_mtime, reverse=True,
        )
        for index, gate in enumerate(gates):
            if index < keep_gates or not verdict(gate):
                kept.append(
                    f".temp/{gate.relative_to(TEMP)} ({human(size_of(gate))}) — "
                    + ("current/recent gate" if index < keep_gates
                       else "no verdict yet; untouched"))
                continue
            for name in ("plain", "sim", "target-plain", "target-sim"):
                copy = gate / name
                if copy.is_dir() and not copy.is_symlink():
                    actions.append(
                        ("delete", copy, size_of(copy),
                         f"regenerable rehearsal copy in {gate.name}; receipts kept"),
                    )
            kept.append(f".temp/{gate.relative_to(TEMP)} (receipts kept)")
        workers = sorted(
            (p for p in port.iterdir()
             if p.is_dir() and not p.is_symlink() and WORKER_RE.match(p.name)),
            key=lambda p: p.stat().st_mtime, reverse=True,
        )
        for index, worker in enumerate(workers):
            delivered = (worker / "report.md").exists() or any(
                worker.glob("p[0-9]*.patch"))
            if index == 0 or not delivered:
                kept.append(
                    f".temp/{worker.relative_to(TEMP)} ({human(size_of(worker))}) — "
                    + ("current dispatch" if index == 0
                       else "no delivery yet; untouched"))
                continue
            for name in ("probe", "bench-base", "bench-new"):
                scratch = worker / name
                if scratch.is_dir() and not scratch.is_symlink():
                    actions.append(
                        ("delete", scratch, size_of(scratch),
                         f"regenerable scratch in {worker.name}; delivery kept"),
                    )
            kept.append(f".temp/{worker.relative_to(TEMP)} (delivery kept)")

    # --- other top-level entries -----------------------------------------
    for entry in sorted(TEMP.iterdir()):
        if entry.name == "director":
            continue
        if entry.name.startswith("brief-"):
            continue
        if not entry.is_dir() or entry.is_symlink():
            continue  # every top-level file is a record
        if entry.name in LIVE_TOP:
            kept.append(f".temp/{entry.name} ({human(size_of(entry))}) — shared cache/archive")
            continue
        if entry.name.startswith("vm-"):
            kept.append(f".temp/{entry.name} ({human(size_of(entry))}) — active VM line")
            continue
        if is_preserved(entry, roots):
            preserved.append(f".temp/{entry.name} ({human(size_of(entry))})")
            continue
        if CAMPAIGN_TOP_RE.match(entry.name):
            rulings.append(
                f".temp/{entry.name} ({human(size_of(entry))}) — "
                "campaign-era working root, not in the preservation register")
            continue
        if SCRATCH_TOP_RE.match(entry.name):
            delete_cache_dirs(entry, entry.name)
            kept.append(f".temp/{entry.name} (records kept)")
            continue
        size = size_of(entry)
        if size is not None and size >= REPORT_MIN:
            rulings.append(
                f".temp/{entry.name} ({human(size)}) — unclassified entry")
        else:
            kept.append(f".temp/{entry.name} ({human(size)}) — unclassified, small")

    return actions, preserved, rulings, kept


def main(argv: list[str]) -> int:
    apply = False
    post = False
    for arg in argv:
        if arg == "--apply":
            apply = True
        elif arg == "--post-commit":
            apply = True
            post = True
        elif arg in ("-h", "--help"):
            print(__doc__)
            return 0
        elif arg != "--dry-run":
            print(f"usage: {sys.argv[0]} [--apply | --post-commit]", file=sys.stderr)
            return 2

    preserved_briefs, preserved_gates, preserved_gate_cs, preserved_paths = preserved_sets()
    missing = preservation_failures(
        preserved_briefs, preserved_gates, preserved_gate_cs, preserved_paths)
    if missing:
        print("PRESERVE MISSING:", file=sys.stderr)
        for entry in missing:
            print(f"  - {entry}", file=sys.stderr)
        print("refusing to plan until the preservation list is reconciled: "
              "restore the evidence or retire the entry in "
              f"{PRESERVE_FILE.relative_to(ROOT)}", file=sys.stderr)
        return 1

    if post:
        problems = process_problems()
        if problems:
            postcommit_log("skipped: " + "; ".join(problems))
            return 0
    else:
        problems = preconditions()
        if problems and apply:
            print("REFUSED:", file=sys.stderr)
            for problem in problems:
                print(f"  - {problem}", file=sys.stderr)
            return 1
        if problems:
            print("NOTE (dry-run continues; --apply would refuse):")
            for problem in problems:
                print(f"  - {problem}")

    actions, preserved, rulings, kept = plan()
    free_before = shutil.disk_usage(ROOT).free

    print(f"repo: {ROOT}")
    print(f"free before: {human(free_before)}")
    print("plan:")
    total = 0
    for kind, path, size, detail in actions:
        if size:
            total += size
        print(f"  {kind.upper():6} {path.relative_to(ROOT)} ({human(size)}) — {detail}")
    for note in preserved:
        print(f"  PRESERVE {note} — sealed evidence, never deleted")
    for note in rulings:
        print(f"  RULING {note} — untouched; adjudicate before deletion")
    for note in kept:
        print(f"  KEEP   {note}")
    if not actions:
        print("  (nothing to delete)")
    print(f"total to free: {human(total)}")
    if rulings:
        print(f"rulings pending: {len(rulings)} entries (see RULING lines); "
              "they are never touched")

    if not apply:
        print("dry-run; pass --apply to delete.")
        return 0

    roots = preserved_roots(preserved_paths)
    failed = 0
    for kind, path, size, detail in actions:
        assert_deletable(path, roots)
        try:
            shutil.rmtree(path)
            print(f"deleted {path.relative_to(ROOT)} ({human(size)})")
        except OSError as error:
            failed += 1
            print(f"FAILED  {path.relative_to(ROOT)}: {error}", file=sys.stderr)

    free_after = shutil.disk_usage(ROOT).free
    print(f"free after: {human(free_after)} (freed {human(free_after - free_before)})")
    if post:
        postcommit_log(
            f"actions={len(actions)} failed={failed} "
            f"freed={human(free_after - free_before)}")
        return 1 if failed else 0
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
