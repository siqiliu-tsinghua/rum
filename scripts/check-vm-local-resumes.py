#!/usr/bin/env python3
"""Check C4 VM input readers in a rustc 1.85 coverage-built suspension_oracle binary.

Run once per feature configuration. The binary must be built with
-C instrument-coverage. Each fixture gets its own fresh LLVM profile.
"""

import argparse
import hashlib
import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import zlib

ROOT = Path(__file__).resolve().parents[1]
TESTS = {
    "ArrayQ": ("predicate_roles::predicates::local_array_rank_match_resumes_before_the_leaf_decision", 2),
    "If": ("control_roles::conditions::local_if_test_resumes_into_the_selected_branch", 1),
    "Switch": ("control_roles::conditions::local_switch_test_resumes_into_the_selected_branch", 1),
}


READERS = {
    "returned_array_q": "ArrayQ",
    "returned_if": "If",
    "returned_switch": "Switch",
}


def uleb(data, offset):
    value = 0
    shift = 0
    while True:
        byte = data[offset]
        offset += 1
        value |= (byte & 127) << shift
        if byte < 128:
            return value, offset
        shift += 7


def resume_names(blob):
    names = {}
    offset = 0
    while offset < len(blob):
        if blob[offset] == 0:
            offset += 1
            continue
        length, offset = uleb(blob, offset)
        compressed, offset = uleb(blob, offset)
        block = blob[offset:offset + (compressed or length)]
        offset += len(block)
        if compressed:
            block = zlib.decompress(block)
        if len(block) != length:
            raise ValueError("truncated LLVM profile names")
        for raw in block.split(b"\x01"):
            if b"local_reader" in raw and any(reader.encode() in raw for reader in READERS):
                names[raw] = int.from_bytes(hashlib.md5(raw).digest()[:8], "little")
    decoded = subprocess.run(
        ["c++filt", "-s", "rust"], input=b"\n".join(names) + b"\n",
        check=True, capture_output=True,
    ).stdout.decode().splitlines()
    selected = {}
    for key, label in zip(names.values(), decoded, strict=True):
        match = re.search(r"::vm::oracle::local_reader::(returned_\w+)$", label)
        if match and match[1] in READERS:
            selected[key] = READERS[match[1]]
    return selected


def entries(path):
    # LLVM 19 raw v10, 64-bit little endian. CounterPtr is relative to its
    # own 64-byte function record; the first u64 is the function entry count.
    raw = path.read_bytes()
    (magic, version, ids, records, pad, counters, after, bitmap, after_bitmap,
     name_bytes, delta, _, _, vtables, vnames, _) = struct.unpack_from("<16Q", raw)
    if (magic, version, vtables, vnames) != (0xff6c70726f667281, 10, 0, 0):
        raise ValueError("expected a rustc 1.85 LLVM 19 raw v10 profile")
    data = 128 + ids
    start = data + records * 64 + pad
    names = start + counters * 8 + after + bitmap + after_bitmap
    wanted = resume_names(raw[names:names + name_bytes])
    found = {}
    for index in range(records):
        pos = data + index * 64
        key, _, relative = struct.unpack_from("<3Q", raw, pos)
        if key not in wanted:
            continue
        offset = (relative - delta + index * 64) % (1 << 64)
        count, = struct.unpack_from("<I", raw, pos + 48)
        name = wanted[key]
        if not count or offset % 8 or offset + count * 8 > counters * 8 or name in found:
            raise ValueError(f"invalid or duplicate entry record for {name}")
        found[name], = struct.unpack_from("<Q", raw, start + offset)
    if found.keys() != TESTS.keys():
        raise ValueError(f"missing resume functions in {path}: found {sorted(found)}")
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve(strict=True)
    scratch = ROOT / ".temp"
    scratch.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="vm-local-resumes-", dir=scratch) as folder:
        for name, (test, expected) in TESTS.items():
            path = Path(folder) / f"{name}.profraw"
            subprocess.run(
                [ROOT / "scripts/run-bounded.py", "--timeout", "120", "--", binary,
                 "--exact", "oracle::fixtures::" + test, "--test-threads=1"],
                cwd=ROOT / "crates/rum-stdlib", check=True,
                env=dict(os.environ, TMPDIR=folder, LLVM_PROFILE_FILE=str(path)),
            )
            actual = entries(path)
            # Each original case now performs a real read twice, once
            # directly and once after an explicit debugger stop.
            if actual != {n: 2 * expected if n == name else 0 for n in TESTS}:
                raise SystemExit(f"{name} dedicated resume counter mismatch: {actual}")
            print(f"{name} resume={actual[name]} off-target=0 PASS", flush=True)


if __name__ == "__main__":
    main()
