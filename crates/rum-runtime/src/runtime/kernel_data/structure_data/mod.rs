use super::super::*;
use super::evaluated_part_selectors::EvaluatedPartSelectors;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};

mod exact_paths;
pub(in crate::runtime) mod replace;
mod selectors;
mod subset_map;
pub(in crate::runtime) use subset_map::SubsetOrder;

pub(in crate::runtime) use exact_paths::normalize_structural_arg_position;
use exact_paths::{collect_exact_paths_for_position_spec, exact_part_component, select_exact_part};
use replace::ReplacePartHeadsMode;
pub(in crate::runtime) use selectors::held_span;
use selectors::{
    AtomicPartSpec, PartSelector, apply_part_selectors, invalid_part_selector_for_part,
    parse_part_selectors, parse_part_selectors_for_part, parse_single_position_spec,
    select_positioned_parts_for_span,
};

/// The result positions of one incoming child, before descending to the
/// next selector. A scalar consumes one level. Group selectors rebuild it
/// and may repeat the same input at multiple distinct output positions.
pub(in crate::runtime) enum PartProjection {
    Scalar,
    Group(Vec<usize>),
}

pub(in crate::runtime) fn part_projection(
    target: &Expr,
    selector: &Expr,
    component: isize,
) -> Option<PartProjection> {
    let matches = |spec: &PartSelector| match spec {
        PartSelector::Single(AtomicPartSpec::Index(i)) => {
            exact_part_component(target, *i) == Some(component)
        }
        PartSelector::Key(key) => association_position_and_value_by_key(target, key)
            .is_some_and(|(index, _)| index == component),
        _ => false,
    };
    let selectors = parse_part_selectors_for_part(std::slice::from_ref(selector))?;
    match selectors.first()? {
        PartSelector::Single(AtomicPartSpec::All) if component > 0 => {
            Some(PartProjection::Group(vec![component as usize - 1]))
        }
        PartSelector::Single(AtomicPartSpec::Span(span)) => {
            let parts = select_positioned_parts_for_span(target, *span)?;
            let index = parts.iter().position(|(i, _)| *i == component)?;
            Some(PartProjection::Group(vec![index]))
        }
        PartSelector::Multi(specs) => {
            let slots: Vec<_> = specs
                .iter()
                .enumerate()
                .filter_map(|(i, spec)| matches(spec).then_some(i))
                .collect();
            (!slots.is_empty()).then_some(PartProjection::Group(slots))
        }
        spec => matches(spec).then_some(PartProjection::Scalar),
    }
}

pub fn exact_position_paths_from_expr(expr: &Expr, spec_expr: &Expr) -> Option<Vec<Vec<isize>>> {
    exact_paths::exact_position_paths_from_expr(expr, spec_expr)
}

/// Returns exact structural paths for Part-style selector expressions.
pub fn exact_position_paths_from_part_selector_exprs(
    expr: &Expr,
    selector_exprs: &EvaluatedPartSelectors,
) -> Option<Vec<Vec<isize>>> {
    let selectors = parse_part_selectors(selector_exprs.as_slice())?;
    Some(collect_exact_paths_for_position_spec(
        expr,
        &selectors,
        ReplacePartHeadsMode::Automatic,
    ))
}

/// Returns the first evaluated expression that is not a valid Part selector.
pub fn invalid_part_selector_expr(selector_exprs: &EvaluatedPartSelectors) -> Option<&Expr> {
    selector_exprs
        .as_slice()
        .iter()
        .find(|selector| parse_part_selectors(std::slice::from_ref(selector)).is_none())
}

pub(in crate::runtime) fn exact_position_paths_from_part_target_selector_exprs(
    expr: &Expr,
    selector_exprs: &EvaluatedPartSelectors,
) -> Option<Vec<Vec<isize>>> {
    let selectors = parse_part_selectors_for_part(selector_exprs.as_slice())?;
    Some(collect_exact_paths_for_position_spec(
        expr,
        &selectors,
        ReplacePartHeadsMode::Automatic,
    ))
}

pub(in crate::runtime) fn invalid_part_target_selector_expr(
    selector_exprs: &EvaluatedPartSelectors,
) -> Option<&Expr> {
    invalid_part_selector_for_part(selector_exprs.as_slice())
}

pub(in crate::runtime) fn selected_expr_from_part_target_selector_exprs(
    session: &mut Session,
    expr: &Expr,
    selector_exprs: &EvaluatedPartSelectors,
) -> Option<Expr> {
    let selectors = parse_part_selectors_for_part(selector_exprs.as_slice())?;
    apply_part_selectors(session, expr, &selectors)
}

pub fn exact_expr_at_path(expr: &Expr, path: &[isize]) -> Option<Expr> {
    exact_paths::exact_expr_at_path(expr, path)
}

pub fn replace_exact_path(expr: Expr, path: &[isize], rhs: Expr) -> Expr {
    exact_paths::replace_exact_path(expr, path, rhs)
}

fn is_plain_list_expr(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call { head, .. } if is_system_symbol_name(head, heads::structure::LIST)
    )
}

fn is_empty_plain_list_expr(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call { head, args }
            if is_system_symbol_name(head, heads::structure::LIST) && args.is_empty()
    )
}

fn structural_head_expr(expr: &Expr) -> Expr {
    match expr {
        Expr::Atom(Atom::Integer(_)) => system_expr("Integer"),
        Expr::Atom(Atom::Rational(_)) => system_expr("Rational"),
        Expr::Atom(Atom::String(_)) => system_expr("String"),
        Expr::Atom(Atom::Symbol(_)) => system_expr("Symbol"),
        Expr::Call { head, .. } => head.as_ref().clone(),
    }
}

pub(in crate::runtime) use replace::vm as vm_replace_part;

/// A failed integer specification cancels the whole batch before any call.
/// Preserve the signed step and the original (possibly bundled) owner.
#[doc(hidden)]
pub enum MapAtPlan {
    Invalid,
    Missing { part: isize, target: Expr },
    Paths(Vec<MapAtPath>),
}

/// Only ordinals and the addressing mode survive a callback or suspension.
#[doc(hidden)]
#[derive(Clone, FrameRootTrace)]
pub struct MapAtPath {
    path: Box<[isize]>,
    selection: MapAtSelection,
}

#[derive(Clone, Copy, PartialEq, Eq, FrameRootTrace)]
enum MapAtSelection {
    Physical,
    // Physical Key slots with an ordinary suffix affected by a prior edit.
    PhysicalKeys,
    // Negative Key ordinals in a batch with positional Association visits.
    Keyed,
    CheckedKeys,
    Positional,
}

// Borrowed owners and the positive proof stay in the selector walk. A
// completed path can discard its per-step provenance at the leaf.
struct MapComponent {
    owner: usize,
    ordinal: isize,
    association: bool,
    keyed: bool,
    flat: bool,
    malformed: bool,
}

struct MapAtBatch {
    paths: Vec<MapAtPath>,
    positional: bool,
    keyed: bool,
    // The original tree pins every borrowed argument slice. Keep the
    // shallowest edit of a call or its head so an independent edit cannot
    // force a whole All traversal to revalidate the same keys per visit.
    edits: HashMap<usize, usize>,
    explicit: Option<bool>,
}

impl MapAtBatch {
    fn save(
        &mut self,
        budget: &mut super::rebuild_budget::Budget<'_>,
        steps: &[MapComponent],
        target: &Expr,
        more: bool,
    ) -> Result<(), EvalError> {
        use MapAtSelection::*;
        let positional = steps.iter().any(|s| s.association && !s.keyed);
        let mut selection = if positional { Positional } else { Physical };
        let mut path = Vec::new();
        budget.reserve(&mut path, steps.len())?;
        let mut stable = true;
        for (depth, s) in steps.iter().enumerate() {
            if depth % 256 == 255 {
                budget.poll()?;
            }
            // A deep edit can repair a malformed held bundle, changing
            // even an ancestor's logical width.
            stable &= self.edits.get(&s.owner).is_none_or(|&d| depth < d)
                && !(s.malformed && !self.paths.is_empty());
            let verified = stable && s.flat;
            let key = s.keyed && !positional;
            if key {
                selection = if verified && selection != CheckedKeys {
                    Keyed
                } else {
                    CheckedKeys
                };
            }
            // ReplaceAt's negative ordinal denotes a verified flat rule.
            // On key-only paths it also remembers the physical Key steps.
            path.push(if key || verified {
                -s.ordinal
            } else {
                s.ordinal
            });
        }
        self.positional |= positional;
        self.keyed |= matches!(selection, Keyed | CheckedKeys);
        if !stable {
            selection = match selection {
                Keyed | CheckedKeys => PhysicalKeys,
                _ => Positional,
            };
        }
        // A head write can change another member of the same group.
        // Only another specification can extend the current path.
        let edit = if let Some(last) = steps.last().filter(|s| s.ordinal == 0) {
            Some((last.owner, steps.len() - 1))
        } else if let Expr::Call { args, .. } = target {
            more.then_some((args.as_ptr() as usize, steps.len()))
        } else {
            None
        };
        if let Some((owner, depth)) = edit {
            if let Some(first) = self.edits.get_mut(&owner) {
                *first = (*first).min(depth);
            } else {
                budget.entry(&mut self.edits)?;
                self.edits.insert(owner, depth);
            }
        }
        budget.push(
            &mut self.paths,
            MapAtPath {
                path: path.into_boxed_slice(),
                selection,
            },
        )
    }
}

fn map_at_missing(
    budget: &mut super::rebuild_budget::Budget<'_>,
    explicit: &mut Option<bool>,
    spec: &Expr,
    owner: &Expr,
    rest: &[PartSelector],
) -> Result<Option<MapAtPlan>, EvalError> {
    let integers = |items: &[Expr]| items.iter().all(|e| expr_as_signed_isize(e).is_some());
    let explicit = *explicit.get_or_insert_with(|| {
        list_items(spec).is_some_and(|items| {
            integers(items) || items.iter().all(|e| list_items(e).is_some_and(integers))
        })
    });
    if !explicit {
        return Ok(None);
    }
    // An atom has no editable head. A later nonzero index still reports
    // the structural head reached by the leading zeros.
    let mut target = budget.copy(owner)?;
    for (i, selector) in rest.iter().enumerate() {
        if i % 256 == 255 {
            budget.poll()?;
        }
        if let PartSelector::Single(AtomicPartSpec::Index(part)) = selector {
            if *part != 0 {
                return Ok(Some(MapAtPlan::Missing {
                    part: *part,
                    target,
                }));
            }
            target = structural_head_expr(&target);
        }
    }
    Ok(None)
}

impl Session {
    #[doc(hidden)]
    pub fn map_at_positions_for_builtin(
        &self,
        expr: &Expr,
        spec: &Expr,
    ) -> Result<MapAtPlan, EvalError> {
        use MapAtSelection::*;
        let items = list_items(spec);
        let step = match items {
            Some([]) => {
                return Ok(MapAtPlan::Paths(vec![MapAtPath {
                    path: Box::new([]),
                    selection: Physical,
                }]));
            }
            Some([item]) => item,
            _ => spec,
        };
        let mut walk = subset_map::SubsetPositions::new(self, expr);
        if let Some(index) = expr_as_signed_isize(step) {
            return walk.map_at_index(self, index);
        }
        let mut batch = MapAtBatch {
            paths: Vec::new(),
            positional: false,
            keyed: false,
            edits: HashMap::new(),
            explicit: None,
        };
        if let Some(selectors) = parse_single_position_spec(spec) {
            if selectors.iter().all(|s| matches!(s, PartSelector::Key(_))) {
                return walk.map_at_keys(self, &selectors);
            }
            if let Some(failure) = walk.map_at_collect(self, spec, &selectors, &mut batch, false)? {
                return Ok(failure);
            }
        } else if let Some(items) = items {
            for (i, item) in items.iter().enumerate() {
                if i % 256 == 255 {
                    self.poll_vm_wake()?;
                }
                let Some(selectors) = parse_single_position_spec(item) else {
                    return Ok(MapAtPlan::Invalid);
                };
                if let Some(failure) =
                    walk.map_at_collect(self, spec, &selectors, &mut batch, i + 1 < items.len())?
                {
                    return Ok(failure);
                }
            }
        } else {
            return Ok(MapAtPlan::Invalid);
        }
        walk.finish_map_at(batch)
    }
}
