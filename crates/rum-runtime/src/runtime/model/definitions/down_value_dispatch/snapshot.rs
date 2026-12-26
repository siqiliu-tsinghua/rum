//! A fresh stage has no user dispatch cache to preserve. Like normal bulk
//! replacement, install ground counts and signatures and leave the wide
//! hash and tagged indexes lazy. Bound both dimensions of the rebuild.

use super::*;
use crate::runtime::session::binary_snapshot::Budget;

type Result<T> = std::result::Result<T, &'static str>;

impl SymbolDefinition {
    pub(in crate::runtime) fn rebuild_snapshot_dispatch(
        &mut self,
        symbol: &Symbol,
        budget: &Budget,
    ) -> Result<()> {
        budget.index_step()?;
        if self.down_values.is_empty() {
            self.down_value_dispatch = None;
            return Ok(());
        }
        let mut ground_count = 0;
        for entry in &self.down_values {
            budget.index_step()?;
            ground_count += usize::from(entry.lhs_is_ground);
        }
        let signatures = budget.signatures(|| {
            let mut signatures = budget.rebuilt_vec(self.down_values.len())?;
            for entry in &self.down_values {
                budget.index_step()?;
                let Some(sig) = signature(symbol, &entry.lhs, budget)? else {
                    return Ok(None);
                };
                signatures.push(sig);
            }
            Ok(Some(signatures))
        })?;
        // This box is included in the session proxy, so charge only its
        // allocation here. The signature storage above is charged to both.
        budget.slots::<DownValueDispatchMetadata>(1)?;
        self.down_value_dispatch = Some(Box::new(DownValueDispatchMetadata {
            ground_count,
            shallow_signatures: signatures,
            dispatch_index: DownValueDispatchIndexCache::default(),
        }));
        Ok(())
    }
}

fn signature(
    symbol: &Symbol,
    lhs: &Expr,
    budget: &Budget,
) -> Result<Option<DownValueShallowSignature>> {
    let Expr::Call { head, args } = strip_hold_pattern(lhs) else {
        return Ok(None);
    };
    if expr_as_symbol(head) != Some(symbol) {
        return Ok(None);
    }
    let mut result = budget.rebuilt_vec(args.len())?;
    for arg in args {
        budget.index_step()?;
        let Some(value) = shallow_arg(arg, budget)? else {
            return Ok(None);
        };
        result.push(value);
    }
    Ok(Some(DownValueShallowSignature { args: result }))
}

fn shallow_arg(mut expr: &Expr, budget: &Budget) -> Result<Option<DownValueShallowArg>> {
    use DownValueShallowArg::*;
    loop {
        expr = strip_hold_pattern(expr);
        if let Some(inner) = pattern_verbatim_inner(expr) {
            return Ok(Some(Exact(budget.copy_expr(inner)?)));
        }
        if let Some((_, inner)) = pattern_named_pattern(expr) {
            expr = inner;
            continue;
        }
        if budget.variable_arity(expr) {
            return Ok(None);
        }
        if let Some(constraint) = pattern_blank_head(expr) {
            return Ok(match constraint {
                None => Some(Any),
                Some(head) => expr_as_symbol(head).copied().map(Head),
            });
        }
        if budget.pattern_syntax(expr)? {
            return Ok(None);
        }
        return Ok(Some(Exact(budget.copy_expr(expr)?)));
    }
}
