//! Expand exact selectors once against the input. Keep duplicates and selector
//! order: each rewrite will read its ordinal from the then-current result.
use super::*;

impl Session {
    pub(in crate::runtime) fn replace_at_positions(
        &self,
        expr: &Expr,
        spec: &Expr,
    ) -> Result<Option<Vec<Vec<isize>>>, EvalError> {
        let mut plan = ExactPositions {
            paths: Vec::new(),
            stack: Vec::new(),
            path: Vec::new(),
            edits: HashMap::new(),
        };
        if let Some(selectors) = parse_single_position_spec(spec) {
            let mut walker = if selectors
                .iter()
                .any(|s| matches!(s, PartSelector::Multi(_)))
            {
                Walker::batch(self)
            } else {
                Walker::new(self)
            };
            plan.collect(&mut walker, expr, &selectors, false)?;
        } else if let Some(items) = list_items(spec) {
            let mut walker = Walker::batch(self);
            for (i, item) in items.iter().enumerate() {
                if i % 256 == 255 {
                    walker.budget.poll()?;
                }
                let Some(selectors) = parse_single_position_spec(item) else {
                    return Ok(None);
                };
                plan.collect(&mut walker, expr, &selectors, i + 1 < items.len())?;
            }
        } else {
            return Ok(None);
        }
        Ok(Some(plan.paths))
    }
}

struct ExactPositions {
    paths: Vec<Vec<isize>>,
    // Reuse the walk's scratch capacity across a list of exact positions.
    stack: Vec<Choice>,
    path: Vec<isize>,
    // Shallowest possible edit to a call or its head. The original target
    // keeps its argument vectors alive through planning. An alias at the
    // same or greater depth may conservatively require another validation.
    edits: HashMap<usize, usize>,
}

struct Choice {
    depth: usize,
    owner: usize,
    stable: bool,
    flat: bool,
    branch: Branch<'static>,
}

impl Walker<'_> {
    fn choices(
        &mut self,
        expr: &Expr,
        selector: &PartSelector,
        plan: &mut ExactPositions,
        stable: bool,
        single: bool,
    ) -> Result<(), EvalError> {
        let Expr::Call { head, args } = expr else {
            return Ok(());
        };
        let depth = plan.path.len();
        let stack = &mut plan.stack;
        let start = stack.len();
        let mut group = Vec::new();
        let mut next = Some(selector);
        while let Some(item) = next {
            if let PartSelector::Multi(items) = item {
                // Reverse expansion on this stack, forward visits on the
                // choice stack. A missing group member cancels this group.
                for (i, child) in items.iter().enumerate() {
                    if i % 256 == 255 {
                        self.budget.poll()?;
                    }
                    self.budget.push(&mut group, child)?;
                }
            } else {
                // A head step needs no rule view. Even a held bundle can
                // expose its head without generating any entry slots.
                let branch = if let PartSelector::Single(AtomicPartSpec::Index(0)) = item {
                    Branch {
                        head: Some(head.clone()),
                        args: args.clone(),
                        association: false,
                        route: Route::default(),
                        plan: None,
                        next: 0,
                        stride: 1,
                        remaining: 1,
                    }
                } else {
                    // One level at a time. ReplaceAt permits signed List
                    // steps on paths that also visit an Association.
                    let step = Positions::Exact(
                        std::slice::from_ref(item),
                        ReplacePartHeadsMode::Automatic,
                    );
                    let Some(branch) = self.branch(expr, None, step, 0, Route::default())? else {
                        stack.truncate(start);
                        return Ok(());
                    };
                    branch
                };
                // A deep edit can complete a malformed, held rule bundle.
                // Future steps below it can then reach different owners.
                let stable =
                    stable && (branch.association || !is_system_symbol_name(head, "Association"));
                let flat = branch.association && SharedArgs::ptr_eq(&branch.args, args);
                // For a single selector the branch gives the exact output
                // count. Wait for a valid step so misses need no buffers.
                if single && branch.remaining != 0 {
                    self.budget.reserve(stack, 1)?;
                    self.budget.reserve(&mut plan.paths, branch.remaining)?;
                }
                self.budget.push(
                    stack,
                    Choice {
                        depth,
                        owner: args.ptr_key(),
                        stable,
                        flat,
                        branch,
                    },
                )?;
            }
            next = group.pop();
        }
        Ok(())
    }
}

impl ExactPositions {
    fn record_edit(
        &mut self,
        budget: &mut Budget<'_>,
        owner: usize,
        depth: usize,
    ) -> Result<(), EvalError> {
        if let Some(earliest) = self.edits.get_mut(&owner) {
            *earliest = (*earliest).min(depth);
        } else {
            budget.entry(&mut self.edits)?;
            self.edits.insert(owner, depth);
        }
        Ok(())
    }

    fn collect(
        &mut self,
        walker: &mut Walker<'_>,
        expr: &Expr,
        selectors: &[PartSelector],
        more_specs: bool,
    ) -> Result<(), EvalError> {
        let Some(first) = selectors.first() else {
            if more_specs {
                if let Expr::Call { args, .. } = expr {
                    self.record_edit(&mut walker.budget, args.ptr_key(), 0)?;
                }
            }
            return walker.budget.push(&mut self.paths, Vec::new());
        };
        self.path.clear();
        let single = !more_specs
            && selectors.len() == 1
            && !matches!(first, PartSelector::Multi(_))
            && self.paths.is_empty()
            && self.stack.capacity() == 0;
        walker.choices(expr, first, self, true, single)?;
        let mut steps = 0usize;
        while let Some(choice) = self.stack.last_mut() {
            steps += 1;
            if steps % 256 == 0 {
                walker.budget.poll()?;
            }
            let Some(component) = choice.branch.step() else {
                self.stack.pop();
                continue;
            };
            let path = &mut self.path;
            path.truncate(choice.depth);
            // Signed user indices are already normalized. A negative ordinal
            // here marks a verified, stable flat Association so All and Span
            // can reuse its validation. Zero still denotes the head.
            let stable = choice.stable
                && self
                    .edits
                    .get(&choice.owner)
                    .is_none_or(|&d| d > choice.depth);
            let encoded = if choice.flat && stable {
                -component
            } else {
                component
            };
            walker.budget.push(path, encoded)?;
            if let Some(selector) = selectors.get(path.len()) {
                if let Some(child @ Expr::Call { .. }) = choice.branch.child(component) {
                    let child = child.clone();
                    walker.choices(&child, selector, self, stable, false)?;
                }
            } else {
                let mut saved = Vec::new();
                walker.budget.reserve(&mut saved, path.len())?;
                saved.extend_from_slice(path);
                // A head change matters even within the same group. Only
                // later specifications can be longer than the current path.
                if component == 0
                    && (more_specs || matches!(selectors.last(), Some(PartSelector::Multi(_))))
                {
                    let (owner, depth) = (choice.owner, choice.depth);
                    self.record_edit(&mut walker.budget, owner, depth)?;
                } else if more_specs {
                    if let Some(Expr::Call { args, .. }) = choice.branch.child(component) {
                        let owner = args.ptr_key();
                        self.record_edit(&mut walker.budget, owner, saved.len())?;
                    }
                }
                walker.budget.push(&mut self.paths, saved)?;
            }
        }
        Ok(())
    }
}
