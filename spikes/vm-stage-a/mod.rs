//! Stage A. This independent Cargo test target consumes the public rum crates.
//! Run from the repository root.
//! ```sh
//! scripts/run-bounded.py --timeout 900 -- scripts/memory-scope.sh rum-vm-a 14G \
//!   env TMPDIR="$PWD/.temp" cargo test -j8 --locked --target-dir .temp/vm-stage-a/target \
//!   --manifest-path spikes/vm-stage-a/Cargo.toml -- --nocapture
//! ```

#![cfg(test)]
#![forbid(unsafe_code)]

mod bytecode;
mod census;
mod frames;
mod host;
mod machine;
mod tests;
mod trace;

type VmResult<T> = Result<T, &'static str>;
