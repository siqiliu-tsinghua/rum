//! SubsetMap selects the entire callback input from one snapshot. Only the
//! resulting structural paths and prepared target cross the callback.
use super::*;
use crate::runtime::kernel_data::rebuild_budget::Budget;
#[cfg(test)]
mod tests;

// User steps have already been normalized. The last slot of a validated
// binary rule is its body. Keep the marker distinct for diagnostics.
const BODY: isize = -1;

#[doc(hidden)]
pub struct SubsetPositions<'a> {
    root: &'a Expr,
    budget: Budget<'a>,
    paths: Vec<Vec<isize>>,
    missing: Option<(Vec<isize>, isize, Expr)>,
    positional: bool,
    proven: Option<usize>,
    index: HashMap<usize, usize>,
    views: Vec<Option<View<'a>>>,
    rebuild: bool,
}

pub(in crate::runtime) enum SubsetOrder<'a> {
    Flat(&'a [Expr]),
    Merged(Vec<&'a Expr>),
}

struct View<'a> {
    order: SubsetOrder<'a>,
    ready: Option<SharedArgs>,
}

#[derive(Clone, Copy)]
struct Owner<'a> {
    head: &'a Expr,
    args: &'a [Expr],
    view: Option<usize>,
    association: bool,
}

struct Choice<'a> {
    owner: Owner<'a>,
    depth: usize,
    prefix: usize,
    positional: bool,
    next: isize,
    step: isize,
    left: usize,
}

fn poll(budget: &Budget<'_>, index: usize) -> Result<(), EvalError> {
    if index % 256 == 255 {
        budget.poll()?;
    }
    Ok(())
}

// Physical paths clone the first prefix (scalar or Key), then append the tail.
fn capacity(depth: usize, len: usize) -> usize {
    if depth > 1 { len.max(4) } else { len }
}

impl Session {
    #[doc(hidden)]
    pub fn subset_positions_for_builtin<'a>(
        &'a self,
        root: &'a Expr,
        spec: &Expr,
        explicit: Option<&[Vec<isize>]>,
    ) -> Result<Option<SubsetPositions<'a>>, EvalError> {
        let mut plan = SubsetPositions::new(self, root);
        // Read only a live proof for this exact System Association. Planning
        // cannot evaluate the owner or populate the stability cache.
        if let Expr::Call { head, args } = root {
            if is_system_symbol_name(head, "Association")
                && self
                    .has_valid_call_stability_proof_for_key(CallStabilityCacheKey::new(head, args))
            {
                plan.budget.poll()?;
                plan.proven = Some(args.ptr_key());
            }
        }
        let items = list_items(spec);
        if let Some(paths) = explicit {
            // A mix of scalars and integer lists has an independent grouped
            // interpretation. Keep the signed paths for diagnostics only.
            let grouped = items.is_some_and(|items| {
                items.iter().any(is_plain_list_expr)
                    && items.iter().any(|item| !is_plain_list_expr(item))
            });
            for (i, path) in paths.iter().enumerate() {
                poll(&plan.budget, i)?;
                plan.integer_path(path, grouped)?;
            }
            if !grouped {
                return Ok(Some(plan));
            }
        }

        // Flat lists are independent selectors. Otherwise prefer a single
        // grouped path, then fall back to the list-of-paths grammar.
        if items.is_none_or(|items| items.iter().any(is_plain_list_expr)) {
            if let Some(selectors) = parse_single_position_spec(spec) {
                plan.collect(&selectors)?;
                return Ok(Some(plan));
            }
        }
        let Some(items) = items else { return Ok(None) };
        let mut batch = Vec::new();
        for (i, item) in items.iter().enumerate() {
            poll(&plan.budget, i)?;
            let Some(selectors) = parse_single_position_spec(item) else {
                return Ok(None);
            };
            plan.collect(&selectors)?;
            // The physical collector extends once per specification. Preserve
            // that growth, including a first batch larger than four slots.
            let count = batch.len() + plan.paths.len();
            if count > batch.capacity() {
                let more = count.max(4).max(batch.capacity() * 2) - batch.len();
                plan.budget.reserve(&mut batch, more)?;
            }
            batch.append(&mut plan.paths);
        }
        plan.paths = batch;
        Ok(Some(plan))
    }
}

impl<'a> SubsetPositions<'a> {
    pub(super) fn new(session: &'a Session, root: &'a Expr) -> Self {
        Self {
            root,
            budget: Budget::new(session),
            paths: Vec::new(),
            missing: None,
            positional: false,
            proven: None,
            index: HashMap::new(),
            views: Vec::new(),
            rebuild: false,
        }
    }

    pub fn paths(&self) -> &[Vec<isize>] {
        &self.paths
    }

    pub fn take_missing(&mut self) -> Option<(Vec<isize>, isize, Expr)> {
        self.missing.take()
    }

    pub fn display_path(&self, path: &mut Vec<isize>) {
        if self.positional {
            path.retain(|&part| part != BODY);
        } else {
            for part in path {
                if *part == BODY {
                    *part = 2;
                }
            }
        }
    }

    fn owner(
        &mut self,
        target: &'a Expr,
        part: Option<isize>,
    ) -> Result<Option<Owner<'a>>, EvalError> {
        let Expr::Call { head, args } = target else {
            return Ok(None);
        };
        let key = args.ptr_key();
        let mut owner = Owner {
            head,
            args,
            view: None,
            association: part != Some(0) && is_system_symbol_name(head, "Association"),
        };
        // A miss beyond the physical width needs no index unless a bundle
        // can expand it. Avoid hashing keys just to emit a diagnostic.
        if part.is_some_and(|p| p.unsigned_abs() > args.len())
            && (!owner.association || self.proven == Some(key) || !may_expand(&self.budget, args)?)
        {
            return Ok(None);
        }
        if owner.association && self.proven != Some(key) {
            let slot = if let Some(&slot) = self.index.get(&key) {
                slot
            } else {
                let order = SubsetOrder::read(&mut self.budget, args)?;
                let slot = self.views.len();
                self.budget.entry(&mut self.index)?;
                self.index.insert(key, slot);
                self.budget.push(
                    &mut self.views,
                    order.map(|order| View { order, ready: None }),
                )?;
                slot
            };
            // Malformed held input remains an ordinary structural call.
            if let Some(view) = &self.views[slot] {
                if !view.physical(args) {
                    owner.view = Some(slot);
                    self.rebuild = true;
                }
            } else {
                owner.association = false;
            }
        }
        Ok(Some(owner))
    }

    fn integer_path(&mut self, path: &[isize], diagnostic_only: bool) -> Result<(), EvalError> {
        let mut target = self.root;
        let mut saved = Vec::new();
        let mut positional = false;
        for (i, &part) in path.iter().enumerate() {
            poll(&self.budget, i)?;
            let selected = self
                .owner(target, Some(part))?
                .and_then(|o| ordinal(part, o.len(self)).map(|index| (o, index)));
            let Some((owner, index)) = selected else {
                // Zero on an atom selects nothing. Diagnostics still follow
                // its structural head through subsequent zeros.
                let mut target = target.clone();
                for (j, &part) in path[i..].iter().enumerate() {
                    poll(&self.budget, j)?;
                    if part != 0 {
                        self.missing
                            .get_or_insert_with(|| (path.to_vec(), part, target));
                        break;
                    }
                    target = structural_head_expr(&target);
                }
                return Ok(());
            };
            if i == 0 {
                let len = path.len() + usize::from(owner.association);
                self.budget.reserve(&mut saved, capacity(path.len(), len))?;
            }
            positional |= owner.association;
            target = owner.descend(self, index, &mut saved)?;
        }
        if !diagnostic_only {
            self.positional |= positional;
            self.budget.push(&mut self.paths, saved)?;
        }
        Ok(())
    }

    fn collect(&mut self, selectors: &[PartSelector]) -> Result<(), EvalError> {
        let mut stack = Vec::new();
        let mut path = Vec::new();
        let mut visit = Some((self.root, 0, false));
        let mut steps = 0usize;
        loop {
            poll(&self.budget, steps)?;
            steps += 1;
            if let Some((node, depth, positional)) = visit.take() {
                if let Some(selector) = selectors.get(depth) {
                    if let Some(owner) = self.owner(node, None)? {
                        self.choices(owner, selector, depth, path.len(), positional, &mut stack)?;
                    }
                } else {
                    // Commit route provenance only at a leaf. A failed
                    // descendant or empty span cannot redirect a keyed edit.
                    self.positional |= positional;
                    let mut saved = Vec::new();
                    self.budget
                        .reserve(&mut saved, capacity(depth, path.len()))?;
                    saved.extend_from_slice(&path);
                    self.budget.push(&mut self.paths, saved)?;
                }
            }
            let Some(choice) = stack.last_mut() else {
                return Ok(());
            };
            if choice.left == 0 {
                stack.pop();
                continue;
            }
            let part = choice.next;
            choice.left -= 1;
            if choice.left > 0 {
                choice.next += choice.step;
            }
            path.truncate(choice.prefix);
            let child = choice.owner.descend(self, part, &mut path)?;
            visit = Some((child, choice.depth + 1, choice.positional));
        }
    }

    fn choices(
        &mut self,
        owner: Owner<'a>,
        selector: &PartSelector,
        depth: usize,
        prefix: usize,
        positional: bool,
        stack: &mut Vec<Choice<'a>>,
    ) -> Result<(), EvalError> {
        let len = owner.len(self);
        let start = stack.len();
        let mut group = Vec::new();
        let mut next = Some(selector);
        while let Some(item) = next {
            let range = match item {
                PartSelector::Multi(items) => {
                    // Expand in reverse for forward visits on the choice stack.
                    for (i, child) in items.iter().enumerate() {
                        poll(&self.budget, i)?;
                        self.budget.push(&mut group, child)?;
                    }
                    next = group.pop();
                    continue;
                }
                PartSelector::Single(AtomicPartSpec::Index(i)) => {
                    ordinal(*i, len).map(|i| (i, 1, 1))
                }
                PartSelector::Single(AtomicPartSpec::All) => Some((1, 1, len)),
                PartSelector::Single(AtomicPartSpec::Span(span)) => {
                    selectors::span_bounds(*span, len)
                        .ok()
                        .flatten()
                        .map(|(i, step, count)| (i as isize + 1, step, count))
                }
                PartSelector::Key(key) if owner.association => {
                    owner.key_ordinal(self, key)?.map(|i| (i, 1, 1))
                }
                PartSelector::Key(_) => None,
            };
            let Some((first, step, left)) = range else {
                stack.truncate(start);
                return Ok(());
            };
            if left > 0 {
                self.budget.push(
                    stack,
                    Choice {
                        owner,
                        depth,
                        prefix,
                        positional: positional
                            || owner.association
                                && first != 0
                                && matches!(item, PartSelector::Single(_)),
                        next: first,
                        step,
                        left,
                    },
                )?;
            }
            next = group.pop();
        }
        Ok(())
    }

    /// Called after preflight. A purely keyed operation retains physical
    /// addresses, even when looking up the keys needed a borrowed view.
    pub fn prepare(mut self) -> Result<(Expr, Vec<Vec<isize>>), EvalError> {
        let mut target = self.root.clone();
        if !self.positional && (self.proven.is_some() || !self.views.is_empty()) {
            for (i, part) in self.paths.iter_mut().flatten().enumerate() {
                poll(&self.budget, i)?;
                if *part == BODY {
                    *part = 2;
                }
            }
        } else if self.rebuild {
            let mut pending = Vec::new();
            for (n, path) in self.paths.iter().enumerate() {
                poll(&self.budget, n)?;
                let mut current = target.clone();
                let mut start = 0;
                for (i, pair) in path.windows(2).enumerate() {
                    poll(&self.budget, i)?;
                    if pair[1] != BODY {
                        continue;
                    }
                    current = exact_expr_at_path(&current, &path[start..i])
                        .ok_or_else(|| EvalError::VmError("invalid subset path".into()))?;
                    start = i;
                    let Expr::Call { args, .. } = &mut current else {
                        return Err(EvalError::VmError("invalid subset owner".into()));
                    };
                    if let Some(&slot) = self.index.get(&args.ptr_key()) {
                        if let Some(view) = &mut self.views[slot] {
                            if view.prepare(&mut self.budget, args)? {
                                self.budget.push(&mut pending, (i, current.clone()))?;
                            }
                        }
                    }
                }
                drop(current);
                // Install changed occurrences bottom up, once per segment.
                if let Some((mut end, mut child)) = pending.pop() {
                    while let Some((start, parent)) = pending.pop() {
                        poll(&self.budget, pending.len())?;
                        child = replace_exact_path(parent, &path[start..end], child);
                        end = start;
                    }
                    target = replace_exact_path(target, &path[..end], child);
                }
            }
        }
        Ok((target, self.paths))
    }
}

impl<'a> View<'a> {
    fn len(&self) -> usize {
        match &self.order {
            SubsetOrder::Flat(items) => items.len(),
            SubsetOrder::Merged(items) => items.len(),
        }
    }

    fn item(&self, i: usize) -> &'a Expr {
        match &self.order {
            SubsetOrder::Flat(items) => &items[i],
            SubsetOrder::Merged(items) => items[i],
        }
    }

    fn physical(&self, args: &[Expr]) -> bool {
        matches!(&self.order, SubsetOrder::Flat(items) if std::ptr::eq(*items, args))
    }

    fn prepare(
        &mut self,
        budget: &mut Budget<'_>,
        args: &mut SharedArgs,
    ) -> Result<bool, EvalError> {
        if self.physical(args) {
            return Ok(false);
        }
        *args = if let Some(ready) = &self.ready {
            ready.clone()
        } else {
            let mut rules = budget.arguments(self.len())?;
            for i in 0..self.len() {
                poll(budget, i)?;
                rules.push(budget.copy(self.item(i))?);
            }
            self.ready.insert(SharedArgs::new(rules)).clone()
        };
        Ok(true)
    }
}

impl<'a> Owner<'a> {
    fn key_ordinal(
        self,
        plan: &SubsetPositions<'a>,
        key: &Expr,
    ) -> Result<Option<isize>, EvalError> {
        for i in 0..self.len(plan) {
            poll(&plan.budget, i)?;
            if flat_association_rule_parts(self.item(plan, i)).is_some_and(|(k, _)| k == key) {
                return Ok(Some(i as isize + 1));
            }
        }
        Ok(None)
    }

    fn len(self, plan: &SubsetPositions<'a>) -> usize {
        self.view
            .and_then(|i| plan.views[i].as_ref())
            .map_or(self.args.len(), View::len)
    }

    fn item(self, plan: &SubsetPositions<'a>, i: usize) -> &'a Expr {
        if let Some(view) = self.view.and_then(|i| plan.views[i].as_ref()) {
            view.item(i)
        } else {
            &self.args[i]
        }
    }

    fn descend(
        self,
        plan: &mut SubsetPositions<'a>,
        part: isize,
        path: &mut Vec<isize>,
    ) -> Result<&'a Expr, EvalError> {
        plan.budget.push(path, part)?;
        if part == 0 {
            return Ok(self.head);
        }
        let item = self.item(plan, part as usize - 1);
        if self.association {
            plan.budget.push(path, BODY)?;
            flat_association_rule_parts(item)
                .map(|(_, value)| value)
                .ok_or_else(|| EvalError::VmError("invalid subset entry".into()))
        } else {
            Ok(item)
        }
    }
}

fn ordinal(part: isize, len: usize) -> Option<isize> {
    if part == 0 {
        Some(0)
    } else {
        normalize_structural_arg_position(part, len).map(|i| i as isize + 1)
    }
}

fn may_expand(budget: &Budget<'_>, args: &[Expr]) -> Result<bool, EvalError> {
    for (i, item) in args.iter().enumerate() {
        poll(budget, i)?;
        if let Expr::Call { head, .. } = item {
            if matches!(head.as_ref(), Expr::Atom(Atom::Symbol(name))
                if matches!(name.name(), "List" | "Association") && name.is_system())
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

// MapAt borrows the same ordinal views and selector ranges as SubsetMap.
// It must re-resolve a visit after earlier writes, so it never prepares a
// replacement tree or carries views across the callback.
impl<'a> SubsetPositions<'a> {
    fn map_at_owner(
        &mut self,
        session: &Session,
        target: &'a Expr,
        part: Option<isize>,
    ) -> Result<Option<Owner<'a>>, EvalError> {
        // Re-establish identity for this exact head AND argument storage on
        // every descent. An alias sharing just the arguments is insufficient.
        if let Expr::Call { head, args } = target {
            if part != Some(0)
                && is_system_symbol_name(head, "Association")
                && session
                    .has_valid_call_stability_proof_for_key(CallStabilityCacheKey::new(head, args))
            {
                self.budget.poll()?;
                return Ok(Some(Owner {
                    head,
                    args,
                    view: None,
                    association: true,
                }));
            }
        }
        self.owner(target, part)
    }

    // Neither a scalar nor {i} needs a pending branch or an edit history.
    pub(super) fn map_at_index(
        &mut self,
        session: &Session,
        part: isize,
    ) -> Result<MapAtPlan, EvalError> {
        let Some((owner, index)) = self
            .map_at_owner(session, self.root, Some(part))?
            .and_then(|o| ordinal(part, o.len(self)).map(|i| (o, i)))
        else {
            return Ok(if part == 0 {
                MapAtPlan::Paths(Vec::new())
            } else {
                MapAtPlan::Missing {
                    part,
                    target: self.budget.copy(self.root)?,
                }
            });
        };
        let selection = if owner.association {
            MapAtSelection::Positional
        } else {
            MapAtSelection::Physical
        };
        let index = if owner.association && owner.view.is_none() {
            -index
        } else {
            index
        };
        let mut paths = Vec::new();
        self.budget.reserve(&mut paths, 1)?;
        let mut path = Vec::new();
        self.budget.reserve(&mut path, 1)?;
        path.push(index);
        paths.push(MapAtPath {
            path: path.into_boxed_slice(),
            selection,
        });
        Ok(MapAtPlan::Paths(paths))
    }

    // A single path of keys uses the original physical addresses. Skip
    // the choice stack and never construct a replacement rule vector.
    pub(super) fn map_at_keys(
        &mut self,
        session: &Session,
        selectors: &[PartSelector],
    ) -> Result<MapAtPlan, EvalError> {
        let mut node = self.root;
        let mut path = Vec::new();
        for (depth, selector) in selectors.iter().enumerate() {
            poll(&self.budget, depth)?;
            let PartSelector::Key(key) = selector else {
                return Ok(MapAtPlan::Invalid);
            };
            let Some(owner) = self
                .map_at_owner(session, node, None)?
                .filter(|o| o.association)
            else {
                return Ok(MapAtPlan::Paths(Vec::new()));
            };
            let Some(index) = owner.key_ordinal(self, key)? else {
                return Ok(MapAtPlan::Paths(Vec::new()));
            };
            if depth == 0 {
                self.budget.reserve(&mut path, selectors.len() * 2)?;
            }
            path.extend([index, 2]);
            if depth + 1 < selectors.len() {
                node = flat_association_rule_parts(owner.item(self, index as usize - 1))
                    .ok_or_else(|| EvalError::VmError("invalid MapAt key".into()))?
                    .1;
            }
        }
        let mut paths = Vec::new();
        self.budget.reserve(&mut paths, 1)?;
        paths.push(MapAtPath {
            path: path.into_boxed_slice(),
            selection: MapAtSelection::Physical,
        });
        Ok(MapAtPlan::Paths(paths))
    }

    pub(super) fn map_at_collect(
        &mut self,
        session: &Session,
        spec: &Expr,
        selectors: &[PartSelector],
        batch: &mut MapAtBatch,
        more: bool,
    ) -> Result<Option<MapAtPlan>, EvalError> {
        let mut stack = Vec::new();
        let mut steps = Vec::new();
        let mut visit = Some(self.root);
        let mut tick = 0;
        loop {
            poll(&self.budget, tick)?;
            tick += 1;
            if let Some(node) = visit.take() {
                let depth = steps.len();
                if let Some(selector) = selectors.get(depth) {
                    let part = match selector {
                        PartSelector::Single(AtomicPartSpec::Index(i)) => Some(*i),
                        _ => None,
                    };
                    let start = stack.len();
                    if let Some(owner) = self.map_at_owner(session, node, part)? {
                        // Start provenance afresh at each step. Only a
                        // completed path commits it to the batch.
                        self.choices(owner, selector, depth, 0, false, &mut stack)?;
                    }
                    if part.is_some() && stack.len() == start {
                        if let Some(missing) = map_at_missing(
                            &mut self.budget,
                            &mut batch.explicit,
                            spec,
                            node,
                            &selectors[depth..],
                        )? {
                            return Ok(Some(missing));
                        }
                    }
                } else {
                    batch.save(&mut self.budget, &steps, node, more)?;
                }
            }
            let Some(choice) = stack.last_mut() else {
                return Ok(None);
            };
            if choice.left == 0 {
                stack.pop();
                continue;
            }
            let part = choice.next;
            choice.left -= 1;
            if choice.left > 0 {
                choice.next += choice.step;
            }
            steps.truncate(choice.depth);
            let owner = choice.owner;
            let association = part != 0 && owner.association;
            self.budget.push(
                &mut steps,
                MapComponent {
                    owner: owner.args.as_ptr() as usize,
                    ordinal: part,
                    association,
                    keyed: association && !choice.positional,
                    flat: association && owner.view.is_none(),
                    malformed: part != 0
                        && !association
                        && is_system_symbol_name(owner.head, "Association"),
                },
            )?;
            visit = Some(if part == 0 {
                owner.head
            } else {
                let item = owner.item(self, part as usize - 1);
                if association {
                    flat_association_rule_parts(item)
                        .ok_or_else(|| EvalError::VmError("invalid MapAt entry".into()))?
                        .1
                } else {
                    item
                }
            });
        }
    }

    pub(super) fn finish_map_at(mut self, mut batch: MapAtBatch) -> Result<MapAtPlan, EvalError> {
        use MapAtSelection::*;
        if batch.keyed {
            for (i, visit) in batch.paths.iter_mut().enumerate() {
                poll(&self.budget, i)?;
                // A positional write can flatten a bundle. Use logical
                // ordinals across the batch only if such a path succeeded.
                if batch.positional {
                    if visit.selection == PhysicalKeys {
                        visit.selection = CheckedKeys;
                    }
                } else if matches!(visit.selection, Keyed | CheckedKeys) {
                    // The exact physical [ordinal, 2] slot can differ from
                    // the value used for lookup in a held bundle. Preserve
                    // its entire suffix unless an earlier edit reached it.
                    let mut path = Vec::new();
                    let keys = visit.path.iter().filter(|part| **part < 0).count();
                    self.budget.reserve(&mut path, visit.path.len() + keys)?;
                    for (depth, &part) in visit.path.iter().enumerate() {
                        poll(&self.budget, depth)?;
                        path.push(part.abs());
                        if part < 0 {
                            path.push(2);
                        }
                    }
                    visit.path = path.into_boxed_slice();
                    visit.selection = Physical;
                }
            }
        }
        Ok(MapAtPlan::Paths(batch.paths))
    }
}
