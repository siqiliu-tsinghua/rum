"""The two producer closures bottom out at the locked Rust library build.

The linked compiler glue is traversed. Check its remaining operands as well,
even for reexports that have no definition in a project compilation unit.
"""
from collections import Counter

from catalog import signature
from ir import require

# These library calls are synchronous. Table callbacks operate on the
# concrete value keys and their hash/equality code. The TLS key supplies
# the default hash seed. Formatting writes to the formatter. None owns a
# session or receives a user callback. The enclosing calls, concrete types
# and edges back into project code are part of the checked graph.
INDIRECT = {
    '<core::fmt::Formatter>::write_fmt': 1,
    '<hashbrown::raw::RawTableInner>::find_or_find_insert_slot_inner': 2,
    '<hashbrown::raw::RawTableInner>::rehash_in_place': 2,
    '<hashbrown::raw::RawTableInner>::rehash_in_place::{closure#0}': 1,
    '<hashbrown::raw::RawTableInner>::resize_inner::<alloc::alloc::Global>': 2,
    'hashbrown::raw::RawTableInner::find_inner': 2,
    '<std::thread::local::LocalKey<core::cell::Cell<(u64, u64)>>>::try_with::'
    '<<std::hash::random::RandomState>::new::{closure#0}, std::hash::random::RandomState>': 1,
}
# Drop glue for the entire Cursor enum includes its Batch variant. The
# two starts cannot create it. See the constructor-flow check in mir.cursor.
BATCH = ('core::ptr::drop_in_place::<alloc::boxed::Box<dyn '
         'rum_runtime::runtime::vm::reconstruct::library::Cursor>>')
# The root-lending publication adds three transparent dispatches of its own:
# the catch_unwind personality shim and its panic payload, and the release
# of a lent root through its Arc's element drop. Nothing else may appear.
RUST_TRY = '__rust_try'
LENT_ROOT_DROP = ('core::ptr::drop_in_place::<dyn '
                  'rum_runtime::runtime::suspension::trace::FrameRootTrace + '
                  'core::marker::Send + core::marker::Sync>')
PANIC_PAYLOAD_DROP = ('core::ptr::drop_in_place::<alloc::boxed::Box<dyn '
                      'core::any::Any + core::marker::Send>>')


def library(reach, sync, ports):
    indirect, unreachable = Counter(), Counter()
    edges, symbols = [], set()
    for node in reach:
        if node.label in ports:
            continue
        if not node.local() and node.indirect:
            counts = indirect if node in sync else unreachable
            counts[node.label] += node.indirect
        for name in node.leaves:
            symbol = name.strip('"')
            require(symbol.startswith(('_R', '_ZN', 'llvm.')) or symbol in {
                '__rust_alloc', '__rust_alloc_zeroed', '__rust_dealloc', 'memcmp'
            }, f'foreign operand {node}: {name}')
            symbols.add(name)
            edges.append(f'{node.label} -> {name}')
    require(indirect == INDIRECT, f'unreviewed synchronous dispatch {indirect}')
    require(unreachable == {BATCH: 1, RUST_TRY: 2, LENT_ROOT_DROP: 1,
                            PANIC_PAYLOAD_DROP: 1},
            f'unreviewed drop or other dispatch {unreachable}')
    print('library', len(symbols), len(edges), signature(edges), sep='\t')
