//! The restricted Extract has no guest entry between validation and handoff.
//! The plan and result are local, so each check offers their entire live peak
//! on top of the session and any enclosing retained receipts.
use super::super::*;
use crate::runtime::debug_tools::resources::retained_expr_bytes;
use std::mem::size_of;

fn ordinary_list(expr: &Expr) -> Option<&[Expr]> {
    let Expr::Call { head, args } = expr else {
        return None;
    };
    (is_plain_list_expr(expr) && expr_as_symbol(head)?.identity().is_none())
        .then_some(args.as_slice())
}

fn positive_singleton(path: &Expr) -> Option<isize> {
    let [index] = ordinary_list(path)? else {
        return None;
    };
    expr_as_signed_isize(index).filter(|i| *i > 0)
}

/// Borrow through both grammar and bounds checks. In particular a later
/// non-singleton or key must still send the entire request to the parser.
struct Positions<'a> {
    paths: &'a [Expr],
    invalid: Option<isize>,
}

fn restricted_positions(args: &SharedArgs) -> Option<Positions<'_>> {
    let [source, positions] = args.as_slice() else {
        return None;
    };
    let len = ordinary_list(source)?.len();
    let paths = ordinary_list(positions)?;
    if !is_empty_plain_list_expr(positions) && !paths.iter().all(is_plain_list_expr) {
        return None;
    }
    for path in paths {
        positive_singleton(path)?;
    }
    for path in paths {
        let index = positive_singleton(path)?;
        if usize::try_from(index).ok()? > len {
            return Some(Positions {
                paths,
                invalid: Some(index),
            });
        }
    }
    Some(Positions {
        paths,
        invalid: None,
    })
}

fn singleton_selector(path: &Expr) -> Option<PartSelector> {
    Some(PartSelector::Single(AtomicPartSpec::Index(
        positive_singleton(path)?,
    )))
}

// The recorder sees the real linked allocations even on an early return
// or an unwind. The production type retains its ordinary Vec drop glue.
#[cfg(test)]
impl Drop for ExtractPositionSpec {
    fn drop(&mut self) {
        growth::release_plan(&mut self.position_specs);
    }
}

const OUTER: usize = size_of::<Vec<PartSelector>>();
const INNER: usize = size_of::<PartSelector>();
const SLOT: usize = size_of::<Expr>();

/// The exact-capacity checks prove B = n * (OUTER + INNER). Each admitted
/// occurrence contributes its source weight even when the clone shrinks.
/// No prior check lends credit and the prefix is never walked again.
#[derive(Default)]
struct Prefix {
    plan: usize,
    capacity: usize,
    occupied: usize,
}

impl Prefix {
    fn live(&self, len: usize) -> Option<usize> {
        let spare = self.capacity.checked_sub(len)?.checked_mul(SLOT)?;
        self.plan.checked_add(self.occupied)?.checked_add(spare)
    }
}

impl Session {
    /// Keep the plan, result and error temporaries off every other armed
    /// call's stack. A grammar miss is the only return to the supplied
    /// handler. All admissions and refusals belong to this invocation.
    #[cold]
    #[inline(never)]
    pub(in crate::runtime) fn run_selected_extract(
        &mut self,
        _: crate::runtime::accounting_mode::ExtractSelection,
        legacy: BuiltinFn,
        head: &Expr,
        args: &SharedArgs,
    ) -> Result<Expr, EvalError> {
        let Some(positions) = restricted_positions(args) else {
            return legacy(self, head, args);
        };
        observe_growth!(let _owner = owner(self, growth::Place::Extract));
        if let Some(index) = positions.invalid {
            observe_growth!(let _step = begin(self, growth::Phase::Select));
            observe_growth!(attempt(self, &Vec::new(), 1, || None));
            observe_growth!(abandon(self, &Vec::new()));
            let failed = [PartSelector::Single(AtomicPartSpec::Index(index))];
            return Ok(self.failed_extract_position(head, args, &failed));
        }

        observe_growth!(let _lifetime = plan_lifetime(self, positions.paths.len()));
        let mut plan = ExtractPositionSpec {
            position_specs: Vec::new(),
            multiple: true,
        };
        if let Err(error) = self.populate_extract_plan(positions.paths, &mut plan) {
            observe_growth!(abandon(self, &Vec::new()));
            return Err(error);
        }

        let mut items = Vec::new();
        let mut prefix = Prefix::default();
        {
            observe_growth!(let _step = begin(self, growth::Phase::Reserve));
            if let Err(error) =
                self.reserve_extract_result(&mut prefix, plan.position_specs.len(), &mut items)
            {
                observe_growth!(abandon(self, &items));
                return Err(error);
            }
            observe_growth!(changed(self, &items));
        }
        for selectors in &plan.position_specs {
            observe_growth!(let _step = begin(self, growth::Phase::Select));
            if let Err(error) =
                self.admit_extract_selection(&mut prefix, &args[0], selectors, items.len())
            {
                observe_growth!(abandon(self, &items));
                return Err(error);
            }
            observe_growth!(attempt(self, &items, 1, || None));
            let Some(value) = apply_part_selectors(self, &args[0], selectors) else {
                observe_growth!(abandon(self, &items));
                return Ok(self.failed_extract_position(head, args, selectors));
            };
            // No key or wrapper can survive the grammar check.
            items.push(value);
            observe_growth!(changed(self, &items));
        }

        let result = {
            observe_growth!(let _publish = begin(self, growth::Phase::Publish));
            let list = system_expr("List");
            if let Err(error) = self.admit_extract_publication(&prefix, &list, items.len()) {
                observe_growth!(abandon(self, &items));
                return Err(error);
            }
            observe_growth!(attempt(self, &items, 0, || None));
            let result = Expr::call(list, items);
            observe_growth!(published(self, &result));
            observe_growth!(plan_live(self, &plan.position_specs, &result));
            result
        };
        drop(plan);
        Ok(result)
    }

    // Diagnose the stack singleton with the shared Part primitives. The
    // residual may retry through the ordinary handler after the limit ends.
    fn failed_extract_position(
        &mut self,
        head: &Expr,
        args: &SharedArgs,
        selectors: &[PartSelector],
    ) -> Expr {
        let failure = diagnose_part_selection_failure(self, &args[0], selectors);
        let residual = Expr::call(head.clone(), args.to_vec());
        if let Some(failure) = failure {
            self.push_part_selection_failure("Extract", failure, &residual);
        }
        residual
    }

    fn refuse_extract(&self) -> EvalError {
        EvalError::MemoryConstraintExceeded {
            limit: self.active_memory_limit().unwrap_or(usize::MAX),
        }
    }

    fn admit_extract_bytes(&self, bytes: Option<usize>) -> Result<(), EvalError> {
        // MAX can be a saturated occurrence measurement, never a valid grant.
        let bytes = bytes
            .filter(|n| *n != usize::MAX)
            .ok_or_else(|| self.refuse_extract())?;
        self.poll_vm_wake()?;
        self.enforce_active_memory_limit_for_projected_bytes(bytes)
    }

    /// Called once per fresh buffer. The requested slots alone are covered.
    /// An excess grant must be dropped before any write, link or handoff.
    fn reserve_extract_buffer<T>(
        &self,
        target: &mut Vec<T>,
        count: usize,
    ) -> Result<(), EvalError> {
        let additional = count;
        observe_growth!(let additional = reserve_request(self, additional));
        if target.try_reserve_exact(additional).is_err() {
            observe_growth!(reserve_failed(self));
            return Err(self.refuse_extract());
        }
        observe_growth!(acquired(self, target));
        if target.capacity() != count {
            observe_growth!(discard(self, target));
            return Err(self.refuse_extract());
        }
        Ok(())
    }

    fn populate_extract_plan(
        &self,
        paths: &[Expr],
        plan: &mut ExtractPositionSpec,
    ) -> Result<(), EvalError> {
        let n = paths.len();
        if n == 0 {
            return Ok(());
        }
        let outer = &mut plan.position_specs;
        let mut bytes = n.checked_mul(OUTER);
        {
            observe_growth!(let _step = begin(self, growth::Phase::Outer));
            self.admit_extract_bytes(bytes)?;
            observe_growth!(plan_attempt(self, outer, n));
            self.reserve_extract_buffer(outer, n)?;
        }
        for path in paths {
            observe_growth!(let _step = begin(self, growth::Phase::Inner));
            bytes = bytes.and_then(|b| b.checked_add(INNER));
            self.admit_extract_bytes(bytes)?;
            let mut inner = Vec::new();
            observe_growth!(plan_attempt(self, outer, 1));
            self.reserve_extract_buffer(&mut inner, 1)?;
            inner.push(singleton_selector(path).ok_or_else(|| self.refuse_extract())?);
            outer.push(inner);
            observe_growth!(linked(self, outer));
        }
        Ok(())
    }

    fn reserve_extract_result(
        &self,
        prefix: &mut Prefix,
        n: usize,
        items: &mut Vec<Expr>,
    ) -> Result<(), EvalError> {
        prefix.plan = n
            .checked_mul(OUTER + INNER)
            .ok_or_else(|| self.refuse_extract())?;
        prefix.capacity = n;
        self.admit_extract_bytes(prefix.live(0))?;
        observe_growth!(attempt(self, items, n, || None));
        self.reserve_extract_buffer(items, n)
    }

    fn admit_extract_selection(
        &self,
        prefix: &mut Prefix,
        source: &Expr,
        selectors: &[PartSelector],
        len: usize,
    ) -> Result<(), EvalError> {
        let (Expr::Call { args, .. }, [PartSelector::Single(AtomicPartSpec::Index(i))]) =
            (source, selectors)
        else {
            return Err(self.refuse_extract());
        };
        let child = usize::try_from(*i)
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| args.get(i))
            .ok_or_else(|| self.refuse_extract())?;
        observe_growth!(selected_child(self, child));
        let weight = retained_expr_bytes(child);
        // The general Part primitive holds the selected leaf while its
        // recursive base case clones it. Admit both before either copy.
        let peak = prefix
            .live(len)
            .and_then(|b| b.checked_add(weight.checked_mul(2)?));
        self.admit_extract_bytes(peak)?;
        prefix.occupied = prefix
            .occupied
            .checked_add(weight)
            .ok_or_else(|| self.refuse_extract())?;
        Ok(())
    }

    fn admit_extract_publication(
        &self,
        prefix: &Prefix,
        list: &Expr,
        len: usize,
    ) -> Result<(), EvalError> {
        let peak = prefix
            .live(len)
            .and_then(|b| b.checked_add(SLOT))
            .and_then(|b| b.checked_add(retained_expr_bytes(list)));
        self.admit_extract_bytes(peak)
    }
}

#[cfg(test)]
mod tests;
