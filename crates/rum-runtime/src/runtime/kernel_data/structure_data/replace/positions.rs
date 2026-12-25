//! ReplacePart and ReplaceAt use value ordinals. ReplacePart also uses
//! these paths for pattern candidates, guard claims and rebuild addresses.
//! ReplaceAt expands exact groups before applying its rules in visit order.
use super::*;
use crate::runtime::kernel_data::rebuild_budget::Budget;
use std::collections::HashMap;
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) enum Positions<'a> {
    Exact(&'a [PartSelector], ReplacePartHeadsMode),
    Pattern { include_heads: bool },
}

fn effective<'a>(expr: &'a Expr, plan: Option<&'a ReplacePlanNode>) -> &'a Expr {
    match plan.and_then(|node| node.action.as_ref()) {
        Some(ReplacePlanAction::Immediate(rhs)) => rhs,
        None => expr,
    }
}

fn ordinal(index: isize, heads: ReplacePartHeadsMode, len: usize) -> Option<isize> {
    if index == 0 {
        return (!matches!(heads, ReplacePartHeadsMode::Exclude)).then_some(0);
    }
    normalize_structural_arg_position(index, len).map(|i| i as isize + 1)
}

// A negative scalar List step disqualifies only branches that also select
// Association values. Ordinary structural paths still allow signed indices.
#[derive(Clone, Copy, Default)]
struct Route {
    association: bool,
    negative_list: bool,
}

struct Branch<'a> {
    head: Option<SharedExpr>,
    args: SharedArgs,
    association: bool,
    route: Route,
    plan: Option<&'a ReplacePlanNode>,
    next: isize,
    stride: isize,
    remaining: usize,
}

impl Branch<'_> {
    fn step(&mut self) -> Option<isize> {
        if self.remaining == 0 {
            return None;
        }
        let component = self.next;
        self.remaining -= 1;
        if self.remaining > 0 {
            self.next += self.stride;
        }
        Some(component)
    }

    fn child(&self, component: isize) -> Option<&Expr> {
        if component == 0 {
            return self.head.as_deref();
        }
        let item = self.args.get(component as usize - 1)?;
        if self.association {
            flat_association_rule_parts(item).map(|(_, value)| value)
        } else {
            Some(item)
        }
    }
}

// An exact rule batch can revisit a wide owner thousands of times. Validate
// its rule order once per batch. Retain the source handle alongside each view
// so a superseded RHS cannot leave a reusable pointer as a cache key.
#[derive(Default)]
struct RuleViews {
    index: HashMap<usize, usize>,
    views: Vec<(SharedArgs, Option<SharedArgs>)>,
}

pub(super) struct Walker<'a> {
    budget: Budget<'a>,
    views: Option<RuleViews>,
}

impl<'a> Walker<'a> {
    pub(super) fn new(session: &'a Session) -> Self {
        Self {
            budget: Budget::new(session),
            views: None,
        }
    }

    pub(super) fn batch(session: &'a Session) -> Self {
        Self {
            budget: Budget::new(session),
            views: Some(RuleViews::default()),
        }
    }

    #[inline]
    fn rules(&mut self, head: &Expr, args: &SharedArgs) -> Result<Option<SharedArgs>, EvalError> {
        if !is_system_symbol_name(head, "Association") {
            return Ok(None);
        }
        let Some(cache) = &mut self.views else {
            return canonical_association_rules(&mut self.budget, args);
        };
        let key = args.ptr_key();
        if let Some(&i) = cache.index.get(&key) {
            return Ok(cache.views[i].1.clone());
        }
        let rules = canonical_association_rules(&mut self.budget, args)?;
        self.budget.entry(&mut cache.index)?;
        cache.index.insert(key, cache.views.len());
        self.budget
            .push(&mut cache.views, (args.clone(), rules.clone()))?;
        Ok(rules)
    }

    fn branch<'p>(
        &mut self,
        expr: &Expr,
        plan: Option<&'p ReplacePlanNode>,
        positions: Positions<'_>,
        depth: usize,
        mut route: Route,
    ) -> Result<Option<Branch<'p>>, EvalError> {
        let selector = match positions {
            Positions::Exact(selectors, heads) => {
                let Some(selector) = selectors.get(depth) else {
                    return Ok(None);
                };
                Some((selector, heads))
            }
            Positions::Pattern { .. } => None,
        };
        let Expr::Call { head, args } = effective(expr, plan) else {
            return Ok(None);
        };
        let rules = self.rules(head, args)?;
        let association = rules.is_some();
        let args = rules.as_ref().unwrap_or(args);
        let len = args.len();
        let all = |heads: bool| (isize::from(!heads), 1, len + usize::from(heads));
        let (next, stride, remaining) = match selector {
            None => all(matches!(
                positions,
                Positions::Pattern {
                    include_heads: true
                }
            )),
            Some((PartSelector::Single(AtomicPartSpec::All), heads)) => {
                all(matches!(heads, ReplacePartHeadsMode::Include))
            }
            Some((PartSelector::Single(AtomicPartSpec::Index(index)), heads)) => {
                route.negative_list |=
                    *index < 0 && is_system_symbol_name(head, heads::structure::LIST);
                let Some(i) = ordinal(*index, heads, len) else {
                    return Ok(None);
                };
                (i, 1, 1)
            }
            Some((PartSelector::Single(AtomicPartSpec::Span(span)), _)) => {
                let Ok(Some((start, step, count))) = selectors::span_bounds(*span, len) else {
                    return Ok(None);
                };
                (start as isize + 1, step, count)
            }
            Some((PartSelector::Key(key), _)) if association => {
                let Some(i) = args.iter().position(|rule| {
                    flat_association_rule_parts(rule).is_some_and(|(k, _)| k == key)
                }) else {
                    return Ok(None);
                };
                (i as isize + 1, 1, 1)
            }
            Some((PartSelector::Key(_) | PartSelector::Multi(_), _)) => return Ok(None),
        };
        route.association |= association && next != 0;
        if route.association && route.negative_list {
            return Ok(None);
        }
        Ok(Some(Branch {
            head: (next == 0).then(|| head.clone()),
            args: args.clone(),
            association,
            route,
            plan,
            next,
            stride,
            remaining,
        }))
    }

    /// Postorder for patterns, selector order for exact paths, including
    /// reverse spans. Only the resulting integer paths outlive this walk.
    pub(super) fn collect<T>(
        &mut self,
        expr: &Expr,
        plan: Option<&ReplacePlanNode>,
        positions: Positions<'_>,
        out: &mut Vec<T>,
        mut make: impl FnMut(&mut Budget<'_>, Vec<isize>) -> Result<T, EvalError>,
    ) -> Result<Range<usize>, EvalError> {
        let start = out.len();
        let mut path = Vec::new();
        // One ordinal never needs a retained parent, child or traversal stack.
        if let Positions::Exact([PartSelector::Single(AtomicPartSpec::Index(index))], heads) =
            positions
        {
            if let Expr::Call { head, args } = effective(expr, plan) {
                let rules = self.rules(head, args)?;
                if let Some(i) = ordinal(*index, heads, rules.as_ref().unwrap_or(args).len()) {
                    self.budget.reserve(&mut path, 1)?;
                    path.push(i);
                    let item = make(&mut self.budget, path)?;
                    self.budget.push(out, item)?;
                }
            }
            return Ok(start..out.len());
        }
        let exact = match positions {
            Positions::Exact(selectors, _) => Some(selectors.len()),
            Positions::Pattern { .. } => None,
        };
        let mut branch = self.branch(expr, plan, positions, 0, Route::default())?;
        if let Some(depth) = exact {
            if branch.is_some() {
                self.budget.reserve(&mut path, depth)?;
            }
        }
        let mut stack = Vec::new();
        let mut steps = 0usize;
        loop {
            steps += 1;
            if steps % 256 == 0 {
                self.budget.poll()?;
            }
            if let Some(mut parent) = branch.take() {
                if let Some(component) = parent.step() {
                    let depth = path.len();
                    self.budget.push(&mut path, component)?;
                    if exact != Some(path.len()) {
                        if let Some(child) = parent.child(component) {
                            let plan = parent.plan.and_then(|node| node.children.get(&component));
                            branch =
                                self.branch(child, plan, positions, path.len(), parent.route)?;
                        }
                    }
                    // Keep a parent only for siblings or a postorder visit.
                    if parent.remaining > 0 || exact.is_none() {
                        self.budget.push(&mut stack, (depth, parent))?;
                    }
                    continue;
                }
            }
            if exact.is_none_or(|depth| depth == path.len()) {
                let saved = if stack.is_empty() {
                    std::mem::take(&mut path)
                } else {
                    let mut saved = Vec::new();
                    self.budget.reserve(&mut saved, path.len())?;
                    saved.extend_from_slice(&path);
                    saved
                };
                let item = make(&mut self.budget, saved)?;
                self.budget.push(out, item)?;
            }
            let Some((depth, parent)) = stack.pop() else {
                return Ok(start..out.len());
            };
            path.truncate(depth);
            branch = Some(parent);
        }
    }
}

mod replace_at;
