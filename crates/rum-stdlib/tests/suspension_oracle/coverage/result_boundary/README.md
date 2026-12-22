# Result boundary pilot

These are mandatory tests under `suspension_oracle`. A Rust `Result` can
propagate a wait after its caller has lost work. Follow the live registration
through the caller, receiving slot and next frame before accepting a change.

## Scope

* The armed `CompoundExpression.sequence` companion must transfer its shadow
  and preserve the arguments and index at each input wait.
* The twelve saved [entries](mod.rs) cover the Fold, SequenceFold, Nest and
  FixedPoint families. They must consume each answer once, including a
  second child scheduled from a resumed `FeedbackAnswer`. An alias may
  still call the saved pointer after replacement. Testing only the usual VM
  spelling misses that path.
* [roles.rs](roles.rs) and [roles/shared.rs](roles/shared.rs) reconcile the
  17 pilot roles and the shared call preparation, direct default fallback
  and input roles against E1. The two shared evaluator roles and three input
  roles remain separate from the 20 local descriptors and 103 variants.
  [replay.rs](replay.rs) forces the native paths through the original E1
  transcript and lifecycle checks.

Every installed name participates in the binding comparison. Only the
owners above have a local proof. Other feedback registrations and Batch
cursor dispatch have no saved-entry certificate here. The excluded C1
registrations are Accumulate, AllTrue, AnyTrue, Differences, Dot, LengthWhile,
MatrixQ, NoneTrue, Select, SelectFirst, SelectPositions, TakeWhile and
VectorQ. Shared synchronous functions still require all branches. The
checked machine and public policies cover transfer, publication, refusal
and retirement. They make no general claim about guest programs, the rest
of the VM, external callbacks or file providers. The compiler and locked
library primitives are trusted at the interfaces described in
[library.py](compiler/library.py).

## Reading a rejection

1. Check [catalog.py](compiler/catalog.py), [closure.py](compiler/closure.py)
   and [transitions.py](compiler/transitions.py) for actual installed targets,
   callers, helper edges and concrete receiver types. The tables cannot
   select the compiler's population. A change under either hash feature
   configuration can break the proof.
2. Inspect the whole enclosing body against [sequence.rs](proof/sequence.rs),
   [prepared.rs](proof/prepared.rs) and [slots.rs](proof/slots.rs). A Continue
   freezes the correct state and binds the actual input and enclosing output.
   A Tail needs the same slot and no pending work through the enclosure.
   A Boundary needs a named [policy](proof/policy/mod.rs). Input and debugger
   stops have different owners. Neither is a successful result.
3. For a changed helper or policy, audit its full syntax, lexical imports,
   lowered branches, macro products and old and new caller and callee sets.
   [items.rs](proof/items.rs) explains the source signatures. The policy
   files identify the owners. The resolved signatures cover emitted
   instances under both features. Safe refactors can also change signatures.
   Establish a new proof and a failing control before changing a signature.
   Investigate any unresolved edge before accepting the change.
4. Confirm the legal cases, targeted rejections and restored legal cases.
   [falsify.py](compiler/falsify.py) removes each save in a private copy.
   Both a lost second prompt and the corresponding frozen E1 failure must
   be observed. A compile failure or a filter matching zero tests is inconclusive.

## Running the check

From the workspace root, with the pinned Rust 1.85.0 toolchain, Python 3
and the locked dependencies cached locally, run the ordinary workspace suite
or focus the integration target. Repeat the target with `--no-default-features`
to exercise the outer E1 registry without hash.

```sh
RUST_TEST_THREADS=8 scripts/run-bounded.py --timeout 2100 -- \
  cargo +1.85.0 test --offline --locked --no-fail-fast -j8 \
  -p rum-stdlib --test suspension_oracle -- --nocapture </dev/null
```

The compiler test builds both configurations in a private directory under
Cargo's test scratch area. It also compiles the mutation controls. Allow
several minutes. The MIR and LLVM evidence is sensitive to the toolchain,
target and build profile. Run the retention checks after editing the tests,
since the local contract fingerprints include Rust and Python test sources.
