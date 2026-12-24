//! Validate the complete evaluated path before allocating replacement nodes.
use super::*;
use crate::runtime::native_stack_guard::NativeStackDepth;

pub(super) struct Plan<'a>(pub(super) Vec<Step<'a>>);

pub(super) struct Step<'a> {
    pub(super) head: &'a SharedExpr,
    pub(super) args: &'a SharedArgs,
    pub(super) slot: usize,
    pub(super) rules: Option<(Vec<Entry<'a>>, &'a Expr)>,
}

pub(super) enum Failure {
    Stop(EvalError),
    Owner,
    Invalid(String),
    Bounds(Expr, Expr),
    Depth(Expr),
    Missing(Expr),
}

impl From<EvalError> for Failure {
    fn from(error: EvalError) -> Self {
        Self::Stop(error)
    }
}

impl Failure {
    pub(super) fn list_selector(selector: &Expr) -> Self {
        Self::Invalid(format!(
            "expected a positive machine-sized integer Part selector, got {selector}"
        ))
    }

    pub(super) fn report(
        self,
        session: &mut Session,
        owner: &Symbol,
        admission: Option<AssociationPartAdmission>,
        selectors: &EvaluatedPartSelectors,
    ) -> Result<(), EvalError> {
        match self {
            Self::Stop(error) => return Err(error),
            Self::Owner => {
                let kind = match admission {
                    Some(a) if a.named => "Association",
                    Some(_) => "List or Association",
                    None => "List",
                };
                session.push_positional_part_assignment_argform(format!(
                    "expected Part assignment owner {owner} to have a current {kind} value"
                ));
            }
            Self::Invalid(message) => session.push_positional_part_assignment_argform(message),
            Self::Bounds(index, container) => {
                session.push_part_bounds_failure("Part", &index, &container)
            }
            Self::Depth(root) => session.push_part_assignment_depth_failure(root, selectors)?,
            Self::Missing(key) => session.push_message(
                "Set",
                "kval",
                format!("The value for the key {key} does not exist."),
            ),
        }
        Ok(())
    }
}

pub(super) fn positive(selector: &Expr) -> Option<usize> {
    let index = expr_as_signed_isize(selector)?.checked_sub(1)?;
    usize::try_from(index).ok()
}

// On the legacy List route selector prevalidation precedes structural
// bounds/depth, which in turn precede the plain-List ancestor check. This
// cold pass is needed only when descent failed before any Association.
fn list_failure(
    budget: &Budget<'_>,
    root: &Expr,
    failed: &Expr,
    remaining: &[Expr],
) -> Result<Failure, EvalError> {
    let mut selected = failed;
    let mut failure = None;
    for (i, selector) in remaining.iter().enumerate() {
        if i % POLL_STRIDE == 0 {
            budget.poll()?;
        }
        let Some(slot) = positive(selector) else {
            return Ok(Failure::list_selector(selector));
        };
        if failure.is_none() {
            match selected {
                Expr::Atom(_) => failure = Some(Failure::Depth(root.clone())),
                Expr::Call { args, .. } => match args.get(slot) {
                    Some(child) => selected = child,
                    None => failure = Some(Failure::Bounds(selector.clone(), selected.clone())),
                },
            }
        }
    }
    Ok(failure.unwrap_or_else(|| {
        Failure::Invalid(format!(
            "expected a plain List at every level of the Part path, got {failed}"
        ))
    }))
}

pub(super) fn association_slot<'a>(
    budget: &Budget<'_>,
    entries: &[Entry<'a>],
    container: &Expr,
    selector: &'a Expr,
    last: bool,
) -> Result<(usize, &'a Expr), Failure> {
    if let Some(key) = selector_key(selector) {
        for (i, entry) in entries.iter().enumerate() {
            if i % POLL_STRIDE == POLL_STRIDE - 1 {
                budget.poll()?;
            }
            if entry.key == key {
                return Ok((i, entry.key));
            }
        }
        return if last {
            Ok((entries.len(), key))
        } else {
            Err(Failure::Missing(key.clone()))
        };
    }
    let Some(position) = expr_as_signed_isize(selector).filter(|n| *n != 0) else {
        return Err(Failure::Invalid(format!(
            "expected a nonzero machine-sized integer, string or Key[expr] Part selector for an Association, got {selector}"
        )));
    };
    let slot = normalize_structural_arg_position(position, entries.len())
        .ok_or_else(|| Failure::Bounds(selector.clone(), container.clone()))?;
    Ok((slot, entries[slot].key))
}

pub(super) fn resolve<'a>(
    budget: &mut Budget<'_>,
    root: &'a Expr,
    admission: Option<AssociationPartAdmission>,
    selectors: &'a [Expr],
    mut depth: NativeStackDepth<'_>,
) -> Result<Plan<'a>, Failure> {
    let mut steps = Vec::new();
    let mut current = root;
    let mut mixed = false;
    for (i, selector) in selectors.iter().enumerate() {
        if i % POLL_STRIDE == 0 {
            budget.poll()?;
        }
        let last = i + 1 == selectors.len();
        let step = match current {
            Expr::Call { head, args } if is_system_symbol_name(head, heads::structure::LIST) => {
                if i == 0 && admission.is_some_and(|a| a.named) {
                    return Err(Failure::Owner);
                }
                let slot = positive(selector).ok_or_else(|| Failure::list_selector(selector))?;
                let Some(child) = args.get(slot) else {
                    return Err(if mixed {
                        Failure::Bounds(selector.clone(), current.clone())
                    } else {
                        list_failure(budget, root, current, &selectors[i..])?
                    });
                };
                current = child;
                Some(Step {
                    head,
                    args,
                    slot,
                    rules: None,
                })
            }
            Expr::Call { head, args } if is_system_symbol_name(head, "Association") => {
                if let Some(entries) = Entry::entries(budget, args)? {
                    mixed = true;
                    let (slot, key) = association_slot(budget, &entries, current, selector, last)?;
                    if !last {
                        // Only a final key may append. Never follow a delayed
                        // computation to discover a container.
                        let entry = entries
                            .get(slot)
                            .ok_or_else(|| Failure::Missing(key.clone()))?;
                        current = entry.value;
                        if entry.delayed
                            && matches!(current, Expr::Call {head,..} if is_system_symbol_name(head, heads::structure::LIST))
                        {
                            return Err(Failure::Invalid(
                                "cannot descend through a delayed List value in a Part assignment"
                                    .into(),
                            ));
                        }
                    }
                    Some(Step {
                        head,
                        args,
                        slot,
                        rules: Some((entries, key)),
                    })
                } else {
                    None
                }
            }
            _ => None,
        };
        let Some(step) = step else {
            if i == 0 && admission.is_some() {
                return Err(Failure::Owner);
            }
            if !mixed {
                return Err(list_failure(budget, root, current, &selectors[i..])?);
            }
            return Err(match current {
                Expr::Atom(_) => Failure::Depth(root.clone()),
                Expr::Call { .. } => Failure::Invalid(format!(
                    "expected a List or Association at this level of the Part path, got {current}"
                )),
            });
        };
        budget.push(&mut steps, step)?;
        if !last {
            // Keep the native byte-limit certificate even on iterative descent.
            // The enclosing guard replaces this sentinel with StackLimitExceeded.
            let Some(child) = depth.child() else {
                return Err(Failure::Depth(root.clone()));
            };
            depth = child;
        }
    }
    Ok(Plan(steps))
}

pub(super) fn single_explicit_key(selectors: &[Expr]) -> Option<&Expr> {
    let [selector] = selectors else { return None };
    explicit_key(selector)
}

fn explicit_key(selector: &Expr) -> Option<&Expr> {
    let Expr::Call { head, args } = selector else {
        return None;
    };
    let name = expr_as_symbol(head)?;
    let [key] = args.as_slice() else { return None };
    (name.is_system_name("Key") && name.identity().is_none()).then_some(key)
}

pub(super) fn selector_key(selector: &Expr) -> Option<&Expr> {
    match selector {
        Expr::Atom(Atom::String(_)) => Some(selector),
        _ => explicit_key(selector),
    }
}

#[derive(Clone, Copy)]
pub(super) struct Entry<'a> {
    pub(super) rule: &'a Expr,
    pub(super) key: &'a Expr,
    pub(super) value: &'a Expr,
    pub(super) delayed: bool,
}
