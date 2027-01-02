//! Static ownership is a property of a qualified symbol, not of the order in
//! which installers or opcode families are visited. Installation is a separate,
//! session-local question; owning a form does not make a handler available.
use super::{BUILTINS, BuiltinSpec, Engine, Session, Symbol};
use crate::runtime::BuiltinDispatch;
use std::{collections::HashMap, hash::BuildHasherDefault, sync::OnceLock};

mod leaves;
mod registrations;
pub use registrations::BuiltinRegistrations;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Owner {
    Instruction,
    Structural,
    Feedback,
    Prepared,
    /// Kernel escapes that issue a guest tail after ordinary Build.
    Release,
    Evaluate,
    Scope,
    Reconstruct,
    Library,
    Native,
    /// Ordinary, installation-attested handler behind the full Build plan.
    Leaf,
    Lazy,
}

// The auxiliary syntax heads have compiler forms but no callable VM primitive.
const SYNTAX: &[&str] = &["List", "Derivative", "Slot", "Default"];
// These library calls share full ordinary preparation with leaves. They
// transfer the prepared operands only after a possible definition miss.
const BUILD_LIBRARY: &[&str] = &[
    "Comap",
    "ComapApply",
    "DeleteMissing",
    "Mean",
    "Median",
    "Operate",
    "Through",
];
pub(super) const OPTION_LIBRARY: &[&str] = &[
    "AlignColumns",
    "Depth",
    "DumpSave",
    "HtmlUnescape",
    "Level",
    "Names",
    "ParseArgs",
    "StringContainsQ",
    "StringCount",
    "StringDelete",
    "StringEndsQ",
    "StringFreeQ",
    "StringIndent",
    "StringMatchQ",
    "StringPosition",
    "StringSplit",
    "StringStartsQ",
    "StringWrap",
    "TemplateApply",
    "UrlDecode",
    "UrlEncode",
    "UrlParse",
];
const GROUPS: &[(Owner, &[&str])] = &[
    (Owner::Instruction, BUILTINS),
    (Owner::Structural, SYNTAX),
    (Owner::Structural, super::catalog::DATA),
    (Owner::Feedback, super::feedback::FAMILY),
    (Owner::Prepared, super::prepared::FAMILY),
    (Owner::Scope, super::scope::FAMILY),
    (Owner::Scope, super::scope::SUPPORT),
    (Owner::Evaluate, &["Evaluate"]),
    (Owner::Release, &["ReleaseHold"]),
    (Owner::Reconstruct, super::reconstruct::FAMILY),
    (Owner::Library, super::comparison::FAMILY),
    (Owner::Library, BUILD_LIBRARY),
    (Owner::Library, OPTION_LIBRARY),
    (Owner::Scope, super::loops::FAMILY),
    (Owner::Lazy, super::lazy::FAMILY),
    (Owner::Lazy, super::lazy::SUPPORT),
    (
        Owner::Scope,
        crate::runtime::builtins_context_loader::vm::FAMILY,
    ),
    (Owner::Scope, super::retirement::FAMILY),
    (Owner::Native, super::catalog::NATIVE),
    (Owner::Feedback, super::catalog::CURSORS),
    (Owner::Leaf, leaves::ARITHMETIC),
    (Owner::Leaf, leaves::COMBINATORICS),
    (Owner::Leaf, leaves::INTEGER_DIGITS),
    (Owner::Leaf, leaves::NUMBER_THEORY),
    (Owner::Leaf, leaves::POLYNOMIALS),
    (Owner::Leaf, leaves::LOGIC),
    (Owner::Leaf, leaves::PREDICATES),
    (Owner::Leaf, leaves::THREADING),
    (Owner::Leaf, leaves::FUNCTIONAL),
    (Owner::Leaf, leaves::STRUCTURE),
    (Owner::Leaf, leaves::STRUCTURE_ORDERING),
    (Owner::Leaf, leaves::ASSOCIATIONS),
    (Owner::Leaf, leaves::ASSOCIATIONS_TRANSFORM),
    (Owner::Leaf, leaves::CSV),
    (Owner::Leaf, leaves::INI),
    (Owner::Leaf, leaves::JSON),
    (Owner::Leaf, leaves::TOML),
    (Owner::Leaf, leaves::YAML),
    (Owner::Leaf, leaves::BYTES),
    (Owner::Leaf, leaves::DIGESTS),
    (Owner::Leaf, leaves::STRINGS),
    (Owner::Leaf, leaves::STRINGS_MATCH),
    (Owner::Leaf, leaves::STRINGS_TEXT),
    (Owner::Leaf, leaves::DATETIME),
    (Owner::Leaf, leaves::RANDOM),
    (Owner::Leaf, leaves::DEBUG),
    (Owner::Leaf, leaves::CONTEXTS),
    (Owner::Leaf, leaves::SYMBOLS),
    (Owner::Leaf, leaves::SCOPING),
    (Owner::Leaf, leaves::CONTROL),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Issue {
    Scope,
    Reconstruct,
    Library,
    Feedback,
    Native,
    LazyConstructor,
    Association,
    PreparedControl,
    First,
}

#[derive(Clone, Copy)]
pub(super) struct Descriptor {
    slot: usize,
    pub owner: Owner,
    /// Which operation may consume an already prepared call. None means the
    /// owner has an instruction-specific ABI; it isn't a default native leaf.
    pub issue: Option<Issue>,
    /// The compiler may select specialized forms only within this owner.
    pub opcode: Option<&'static str>,
    /// Resolve live preparation before operands and scan definitions before
    /// constructing data or issuing the owner's terminal operation.
    pub build: bool,
    drivers: u8,
}

impl Descriptor {
    fn new(slot: usize, owner: Owner, name: &'static str) -> Self {
        // Secondary forms stay *inside* their primary owner's entry. E.g.
        // Fold with a compiled accumulator is not a second native Fold.
        // Existing support names keep their single slot. The preparation
        // plan does not confer a handler ABI on absent or metadata heads.
        let build = match owner {
            Owner::Leaf | Owner::Evaluate | Owner::Release => true,
            Owner::Library => BUILD_LIBRARY.contains(&name) || OPTION_LIBRARY.contains(&name),
            Owner::Structural => !SYNTAX.contains(&name),
            Owner::Instruction => name == "Sequence",
            // These selectors and XML conversions need the same live plan
            // as their data. Only positive scalar lazy Part has a guest tail.
            Owner::Native => matches!(
                name,
                "Part" | "Extract" | "FromXml" | "ToXml" | "Unevaluated"
            ),
            Owner::Lazy => matches!(name, "LazyList" | "UpTo"),
            Owner::Scope => matches!(
                name,
                "Blank"
                    | "Pattern"
                    | "PatternTest"
                    | "Condition"
                    | "Exception"
                    | "OptionsPattern"
                    | "Hold"
                    | "HoldComplete"
                    | "Style"
                    | "File"
            ),
            _ => false,
        };
        let issue = match (owner, name) {
            _ if build => None,
            (Owner::Instruction, "If" | "CompoundExpression") => Some(Issue::PreparedControl),
            (Owner::Instruction, "Association") => Some(Issue::Association),
            (Owner::Instruction, "Scan") => Some(Issue::Library),
            (Owner::Instruction, "Map" | "Values") | (Owner::Scope, _) => Some(Issue::Scope),
            (Owner::Reconstruct, "Inner") => Some(Issue::Feedback),
            (Owner::Reconstruct, _) => Some(Issue::Reconstruct),
            (Owner::Library, _) => Some(Issue::Library),
            (Owner::Lazy, "First") => Some(Issue::First),
            (Owner::Lazy, n) if super::lazy::needs_cursor(n) => Some(Issue::Library),
            (Owner::Lazy, _) => Some(Issue::LazyConstructor),
            (Owner::Native, _) => Some(Issue::Native),
            (Owner::Feedback, n) if super::catalog::CURSORS.contains(&n) => Some(Issue::Feedback),
            _ => None,
        };
        Self {
            slot,
            owner,
            issue,
            drivers: driver_dependencies(owner, issue, name),
            build,
            opcode: match (owner, name) {
                _ if build => None,
                (Owner::Instruction | Owner::Structural, _)
                | (Owner::Feedback, "Fold")
                | (Owner::Prepared, "Rule" | "SetDelayed")
                | (Owner::Native, "Stack") => Some(name),
                _ => None,
            },
        }
    }

    /// Ordinary terminal opcodes. They keep their compact instructions for
    /// eager operands, but may use exactly the same Build tail as a leaf.
    /// Not a grant for the held/special instructions in the same family.
    pub fn primitive(self) -> bool {
        matches!(
            self.opcode,
            Some(
                "Plus"
                    | "Print"
                    | "Times"
                    | "Min"
                    | "Equal"
                    | "Less"
                    | "LessEqual"
                    | "EvenQ"
                    | "OddQ"
                    | "IntegerQ"
                    | "Throw"
                    | "Subtract"
                    | "Divide"
                    | "Length"
                    | "SameQ"
                    | "Reverse"
                    | "Unequal"
                    | "ToUpperCase"
                    | "Power"
                    | "Greater"
                    | "Mod"
                    | "Identity"
            )
        )
    }

    /// Changing write permission alone leaves the preparation and
    /// instruction contract of these routes intact.
    pub fn ignores_protection(self) -> bool {
        self.scoped()
            || self.primitive()
            || matches!(self.opcode, Some("Function" | "Input" | "InputString"))
            || matches!(self.owner, Owner::Prepared | Owner::Release)
    }

    pub fn scoped(self) -> bool {
        self.issue.is_some() && self.owner != Owner::Instruction
    }
}

#[derive(Clone, Copy)]
pub(super) enum DriverKind {
    Feedback,
    Library,
    Association,
    Array,
    Iterator,
}
impl DriverKind {
    fn bit(self) -> u8 {
        1 << self as u8
    }
}
fn driver_dependencies(owner: Owner, issue: Option<Issue>, name: &str) -> u8 {
    let mut bits = 0;
    if owner == Owner::Feedback || matches!(issue, Some(Issue::Feedback | Issue::Association)) {
        bits |= DriverKind::Feedback.bit();
    }
    if matches!(issue, Some(Issue::Library | Issue::First))
        || matches!(owner, Owner::Library | Owner::Reconstruct)
        || name == "Map"
    {
        bits |= DriverKind::Library.bit();
    }
    if owner == Owner::Prepared {
        bits |= DriverKind::Association.bit();
    }
    if matches!(name, "Table" | "Do" | "Product" | "Sum") {
        bits |= DriverKind::Iterator.bit();
    }
    if name == "ArrayQ" {
        bits |= DriverKind::Array.bit();
    }
    bits
}

struct Index {
    dense: Box<[Option<Descriptor>]>,
    sparse: HashMap<u32, Descriptor, BuildHasherDefault<crate::runtime::RuntimeCacheHasher>>,
}
const COUNT: usize = {
    let mut i = 0;
    let mut n = 0;
    while i < GROUPS.len() {
        n += GROUPS[i].1.len();
        i += 1;
    }
    n
};

// Mirror Index::new at compile time. Construction and restore need only
// this dense slot, even before the process has initialized the route index.
const EXTRACT_SLOT: usize = {
    let mut slot = 0;
    let mut found = None;
    let mut group = 0;
    while group < GROUPS.len() {
        let names = GROUPS[group].1;
        let mut i = 0;
        while i < names.len() {
            if matches!(names[i].as_bytes(), b"Extract") {
                assert!(found.is_none(), "duplicate Extract route");
                found = Some(slot);
            }
            slot += 1;
            i += 1;
        }
        group += 1;
    }
    assert!(slot == COUNT);
    match found {
        Some(index) => index,
        None => panic!("missing Extract route"),
    }
};

impl Index {
    #[inline(never)]
    fn new(groups: &[(Owner, &[&'static str])]) -> Self {
        let mut index = Self {
            dense: vec![None; COUNT * 8].into_boxed_slice(),
            sparse: Default::default(),
        };
        let mut slot = 0;
        for &(owner, names) in groups {
            for &name in names {
                index.install(slot, owner, name);
                slot += 1;
            }
        }
        index
    }

    // Route construction is a one-time operation. Keep interning and
    // duplicate checking out of the enclosing table builder.
    #[inline(never)]
    fn install(&mut self, slot: usize, owner: Owner, name: &'static str) {
        let id = Symbol::system(name).interned_id();
        let d = Descriptor::new(slot, owner, name);
        let old = match self.dense.get_mut(id as usize) {
            Some(cell) => cell.replace(d),
            None => self.sparse.insert(id, d),
        };
        assert!(old.is_none(), "duplicate VM route owner: {name}");
    }
}

pub(super) fn descriptor(symbol: &Symbol) -> Option<Descriptor> {
    static INDEX: OnceLock<Index> = OnceLock::new();
    if symbol.identity().is_some() || !symbol.is_system() {
        return None;
    }
    let index = INDEX.get_or_init(|| Index::new(GROUPS));
    let id = symbol.interned_id();
    match index.dense.get(id as usize) {
        Some(slot) => *slot,
        None => index.sparse.get(&id).copied(),
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Grant {
    #[default]
    Catalog,
    /// A supplied handler and dispatch kind, never an instruction grant.
    Extension,
    /// A supplied, strictly handlerless declaration: preparation, no ABI.
    Metadata,
    /// Re-registering the catalog implementation is not a new host handler.
    Withdrawn,
    /// A metadata overlay may not promote a fallback handler at bind time.
    Inherited,
}

#[derive(Default, Clone, Copy)]
struct Binding {
    generation: u64,
    id: u32,
    grant: Grant,
    // A property of the untouched installation, independent of permission.
    stock_extract: bool,
}

/// Only a VM has a grants table. Generation zero denotes the trusted initial
/// constructor (no public registration could intervene). A write withdraws
/// the grant even when the kernel merges a handlerless spec with its fallback.
pub(super) struct Bindings {
    pub generation: u64,
    drivers: [u64; 5],
    /// Static descriptors index the prefix. Only downstream installations
    /// outside that index need the sorted, interned-id suffix.
    slots: Vec<Binding>,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            generation: 0,
            drivers: [0; 5],
            slots: vec![Binding::default(); COUNT],
        }
    }
}

impl Bindings {
    #[cfg(test)]
    pub fn layout(&self) -> (usize, usize) {
        (self.slots.capacity(), size_of::<Binding>())
    }
    pub fn bytes(&self) -> usize {
        self.slots.capacity() * size_of::<Binding>()
    }
    pub(super) fn advance(&mut self) {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("VM binding generation exhausted");
    }
    pub fn installed_driver(&mut self, kind: DriverKind) {
        self.advance();
        self.drivers[kind as usize] = self.generation;
    }
    fn sparse(&self, id: u32) -> Result<usize, usize> {
        self.slots[COUNT..]
            .binary_search_by_key(&id, |b| b.id)
            .map(|i| COUNT + i)
            .map_err(|i| COUNT + i)
    }
    pub fn withdraw(&mut self, symbol: Symbol, spec: BuiltinSpec, prior: Option<BuiltinSpec>) {
        self.advance();
        let id = symbol.interned_id();
        let slot = match descriptor(&symbol) {
            Some(d) => d.slot,
            None => self.sparse(id).unwrap_or_else(|i| {
                self.slots.insert(i, Binding::default());
                i
            }),
        };
        // Test the supplied spec, not the post-merge handler. Equality can
        // only veto reuse; neither it nor a matching name grants an opcode.
        let grant = if spec.handler.is_none() && prior.is_some_and(|s| s.handler.is_some()) {
            Grant::Inherited
        } else if spec.handler.is_none() && spec.dispatch == BuiltinDispatch::None {
            Grant::Metadata
        } else if spec.handler.is_none()
            || spec.dispatch == BuiltinDispatch::None
            || (prior == Some(spec) && self.slots[slot].grant != Grant::Extension)
        {
            Grant::Withdrawn
        } else {
            Grant::Extension
        };
        self.slots[slot] = Binding {
            generation: self.generation,
            id,
            grant,
            stock_extract: false,
        };
    }

    fn attest(&mut self, since: u64) {
        self.advance();
        for slot in &mut self.slots[..COUNT] {
            if slot.generation > since && slot.grant != Grant::Inherited {
                slot.generation = self.generation;
                slot.grant = Grant::Catalog;
                slot.stock_extract = false;
            }
        }
        // A catalog handler without a VM owner is *not* a host extension.
        // Preserve earlier host registrations and genuinely handlerless
        // metadata. The sparse slot binds the installed identity and epoch;
        // a bare VM need not intern these names or reserve routes for them.
        let mut i = 0;
        self.slots.retain(|slot| {
            i += 1;
            i <= COUNT || slot.generation <= since || slot.grant == Grant::Metadata
        });
        self.slots.shrink_to_fit();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum State {
    Canonical,
    Absent,
    Structural,
    Dynamic,
    Replaced,
}

impl Engine {
    pub(super) fn generation(&self) -> u64 {
        self.debug.bindings.generation
    }
    pub(super) fn head_generation(&self, d: Descriptor) -> u64 {
        let debug = &self.debug;
        let bindings = &debug.bindings;
        let slot = bindings.slots[d.slot];
        if slot.grant != Grant::Catalog {
            return slot.generation;
        }
        let mut version = slot.generation;
        for (i, at) in bindings.drivers.iter().enumerate() {
            if d.drivers & (1 << i) != 0 {
                version = version.max(*at);
            }
        }
        version
    }
    pub(super) fn extension_epoch(&self, name: Symbol) -> Option<u64> {
        self.registration_epoch(name, Grant::Extension)
    }
    pub(super) fn metadata_epoch(&self, name: Symbol) -> Option<u64> {
        self.registration_epoch(name, Grant::Metadata)
    }
    fn registration_epoch(&self, name: Symbol, grant: Grant) -> Option<u64> {
        let debug = &self.debug;
        if !name.is_system() || name.identity().is_some() {
            return None;
        }
        let bindings = &debug.bindings;
        let slot = match descriptor(&name) {
            Some(d) => d.slot,
            None => bindings.sparse(name.interned_id()).ok()?,
        };
        let binding = bindings.slots[slot];
        (binding.grant == grant).then_some(binding.generation)
    }
    pub(super) fn state(&self, desc: Option<Descriptor>, spec: Option<BuiltinSpec>) -> State {
        let Some(d) = desc else {
            return if spec.is_some() {
                State::Dynamic
            } else {
                State::Absent
            };
        };
        let debug = &self.debug;
        let grant = &debug.bindings.slots[d.slot];
        if grant.grant != Grant::Catalog {
            return State::Replaced;
        }
        match spec {
            Some(s) if s.handler.is_some() && s.dispatch != BuiltinDispatch::None => {
                State::Canonical
            }
            Some(s) if d.build && s.handler.is_none() && s.dispatch == BuiltinDispatch::None => {
                State::Structural
            }
            None if d.owner == Owner::Structural && !d.build => State::Structural,
            _ => State::Absent,
        }
    }
}

impl Session {
    pub(in crate::runtime) fn vm_bindings_vacant(&self) -> bool {
        self.engine.generation() == 0
    }

    pub(in crate::runtime) fn vm_stock_core_untouched(&self) -> bool {
        self.has_stock_extract()
            && self.engine.debug.bindings.slots[EXTRACT_SLOT].generation == self.engine.generation()
    }

    pub(in crate::runtime) fn mark_stock_extract(
        &mut self,
        _: crate::runtime::session::session_state::StockCore,
    ) {
        let slot = &mut self.engine.debug.bindings.slots[EXTRACT_SLOT];
        debug_assert!(!slot.stock_extract && slot.grant == Grant::Catalog);
        slot.stock_extract = true;
    }

    pub(in crate::runtime) fn clear_stock_extract(&mut self) {
        self.engine.debug.bindings.slots[EXTRACT_SLOT].stock_extract = false;
    }

    pub(in crate::runtime) fn has_stock_extract(&self) -> bool {
        self.engine.debug.bindings.slots[EXTRACT_SLOT].stock_extract
    }

    pub(in crate::runtime) fn matches_stock_extract(&self, symbol: &Symbol) -> bool {
        let slot = &self.engine.debug.bindings.slots[EXTRACT_SLOT];
        symbol.interned_id() == slot.id && slot.stock_extract
    }

    /// A catalog-attested ordinary builtin with no live capability refusal.
    /// Stability shortcuts that bypass the builtin-effect check consult this
    /// before assuming the kernel's canonical handler runs.
    pub(in crate::runtime) fn vm_catalog_builtin_is_canonical(&self, symbol: Symbol) -> bool {
        let Some(spec) = self.builtin_dispatch_spec_for_symbol(&symbol) else {
            return false;
        };
        spec.dispatch == crate::runtime::BuiltinDispatch::Ordinary
            && spec.handler.is_some()
            && self.engine.state(descriptor(&symbol), Some(spec)) == State::Canonical
            && self.capability_policy.allows(spec.capability)
            && !self.value_q_refuses_capability(spec.capability)
    }

    pub(super) fn bind_vm_catalog(&mut self, since: u64) {
        let debug = &mut self.engine.debug;
        debug.bindings.attest(since);
        self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::VmExecution);
    }
    /// Attest exactly the effective spec just installed by the test fixture.
    /// Not an API for host overrides and never resets another symbol's grant.
    #[cfg(test)]
    pub(in crate::runtime) fn register_vm_fixture(&mut self, spec: BuiltinSpec) {
        let since = self.engine.generation();
        self.register_builtin(spec);
        self.bind_vm_catalog(since);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[should_panic(expected = "duplicate VM route owner: MatchQ")]
    fn a_second_owner_cannot_steal_an_installed_route() {
        Index::new(&[
            (Owner::Reconstruct, &["MatchQ"]),
            (Owner::Native, &["MatchQ"]),
        ]);
    }
}

#[cfg(test)]
mod origin;
