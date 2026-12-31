use super::*;
use crate::vm_cursors::options;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

pub(crate) fn start(s: &mut Session, owner: OptionConsumer, args: SharedArgs) -> library::Result {
    #[cfg(test)]
    s.test_note_relation("vm handler", args.len(), 0);
    let single = owner == OptionConsumer::DuplicateFreeQ;
    let (data, explicit) = split_same_test_options(&args, if single { 1 } else { 2 });
    if single && data.len() != 1 {
        return Ok(Next::Done(s.invalid_call_with_exact_arg_count(
            owner.symbol_name(),
            &args,
            1,
        )));
    }
    options::read(s, owner, args.clone(), explicit.iter())
}

// The prior Options cursor is still live at this transition. Project the
// destination shell, every side slot, the scalar rows and all cloned roots.
fn cursor_storage<T>(left: usize, right: usize, rows: Option<usize>) -> Option<usize> {
    let slots = left.checked_add(right)?.checked_mul(size_of::<Expr>())?;
    size_of::<T>().checked_add(slots)?.checked_add(rows?)
}

fn copy_side(_s: &mut Session, items: &[Expr]) -> Vec<Expr> {
    #[cfg(test)]
    _s.test_note_relation("side reserve", items.len(), 0);
    let side = items.to_vec();
    #[cfg(test)]
    _s.test_note_relation("side copied", side.len(), side.capacity());
    side
}

pub(crate) fn finish_options(
    s: &mut Session,
    owner: OptionConsumer,
    args: SharedArgs,
    opts: &[Expr],
) -> library::Result {
    use OptionConsumer::*;
    let n = owner.symbol_name();
    let test = crate::vm_cursors::options::same_test(opts);
    let single = owner == DuplicateFreeQ;
    let (data, _) = split_same_test_options(&args, if single { 1 } else { 2 });
    let residual = || Expr::call_with_shared_args(system_expr(n), args.clone());
    if single {
        let Some(items) = list_items(&data[0]) else {
            return Ok(Next::Done(residual()));
        };
        return Ok(match test {
            None => Next::Done(predicate_bool_expr(expr_set(items).len() == items.len())),
            Some(same_test) => {
                let storage = cursor_storage::<DuplicateFreeSameTestState>(items.len(), 0, Some(0));
                s.admit_same_test_storage(storage, items.iter().chain([same_test]))?;
                let state = DuplicateFreeSameTestState {
                    same_test: same_test.clone(),
                    items: copy_side(s, items),
                    lhs_index: 0,
                    rhs_index: 1,
                };
                if state.items.capacity() != state.items.len() {
                    s.admit_same_test_storage(
                        cursor_storage::<DuplicateFreeSameTestState>(
                            state.items.capacity(),
                            0,
                            Some(0),
                        ),
                        items.iter().chain([same_test]),
                    )?;
                }
                Next::Run(Box::new(state))
            }
        });
    }
    let kind = match owner {
        ContainsAll => SameTestRelationKind::ContainsAll,
        ContainsAny => SameTestRelationKind::ContainsAny,
        ContainsExactly => SameTestRelationKind::ContainsExactly,
        ContainsNone => SameTestRelationKind::ContainsNone,
        ContainsOnly => SameTestRelationKind::ContainsOnly,
        SubsetQ => SameTestRelationKind::Subset,
        DisjointQ => SameTestRelationKind::Disjoint,
        IntersectingQ => SameTestRelationKind::Intersecting,
        _ => return Err(EvalError::VmError("invalid containment operation".into())),
    };
    let Some((lhs, rhs)) = two_list_args(data) else {
        return Ok(Next::Done(
            if data.len() == 2 || data.len() == 1 && is_contains_operator_kind(kind) {
                residual()
            } else {
                s.invalid_call_with_exact_arg_count(n, &args, 2)
            },
        ));
    };
    if let Some(same_test) = test {
        #[cfg(test)]
        s.test_note_relation("vm matrix", lhs.len(), rhs.len());
        let storage = cursor_storage::<SameTestMatrixState>(
            lhs.len(),
            rhs.len(),
            matrix::storage(lhs.len(), rhs.len()),
        );
        let roots = || lhs.iter().chain(rhs.iter()).chain([same_test]);
        s.admit_same_test_storage(storage, roots())?;
        let state = SameTestMatrixState {
            matches: matrix::allocate(s, lhs.len(), rhs.len()),
            same_test: same_test.clone(),
            lhs: copy_side(s, lhs),
            rhs: copy_side(s, rhs),
            lhs_index: 0,
            rhs_index: 0,
            kind,
        };
        if s.active_memory_limit().is_some() {
            let actual = cursor_storage::<SameTestMatrixState>(
                state.lhs.capacity(),
                state.rhs.capacity(),
                matrix::actual(&state.matches),
            );
            if actual != storage {
                s.admit_same_test_storage(actual, roots())?;
            }
        }
        return Ok(Next::Run(Box::new(state)));
    }
    let result = match kind {
        SameTestRelationKind::ContainsExactly => expr_counts(lhs) == expr_counts(rhs),
        SameTestRelationKind::Subset | SameTestRelationKind::ContainsAll => {
            let set = expr_set(lhs);
            rhs.iter().all(|e| set.contains(e))
        }
        SameTestRelationKind::ContainsOnly => {
            let set = expr_set(rhs);
            lhs.iter().all(|e| set.contains(e))
        }
        _ => {
            let set = expr_set(rhs);
            let common = lhs.iter().any(|e| set.contains(e));
            if matches!(
                kind,
                SameTestRelationKind::Disjoint | SameTestRelationKind::ContainsNone
            ) {
                !common
            } else {
                common
            }
        }
    };
    Ok(Next::Done(predicate_bool_expr(result)))
}

impl Cursor for DuplicateFreeSameTestState {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(a) = answer {
            if is_true_expr(&a) {
                return Ok(Next::Done(predicate_bool_expr(false)));
            }
            self.rhs_index += 1;
        }
        if self.rhs_index >= self.items.len() {
            self.lhs_index += 1;
            self.rhs_index = self.lhs_index + 1;
        }
        if self.rhs_index >= self.items.len() {
            return Ok(Next::Done(predicate_bool_expr(true)));
        }
        let call = Expr::call(
            self.same_test.clone(),
            vec![
                self.items[self.lhs_index].clone(),
                self.items[self.rhs_index].clone(),
            ],
        );
        Ok(Next::Call(call, self))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.items.capacity(), size_of::<Expr>());
    }
}

impl Cursor for SameTestMatrixState {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(value) = answer {
            let (i, j) = (self.lhs_index, self.rhs_index);
            self.matches[i][j] = is_true_expr(&value);
            self.rhs_index += 1;
        }
        if self.rhs_index == self.rhs.len() {
            self.rhs_index = 0;
            self.lhs_index += 1;
        }
        if self.lhs_index >= self.lhs.len() || self.rhs.is_empty() {
            return Ok(Next::Done(predicate_bool_expr(same_test_relation_result(
                self.kind,
                &self.matches,
                self.lhs.len(),
                self.rhs.len(),
            ))));
        }
        let call = Expr::call(
            self.same_test.clone(),
            vec![
                self.lhs[self.lhs_index].clone(),
                self.rhs[self.rhs_index].clone(),
            ],
        );
        Ok(Next::Call(call, self))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.lhs.capacity(), size_of::<Expr>());
        v.visit_vm_capacity(self.rhs.capacity(), size_of::<Expr>());
        matrix::visit(&self.matches, v);
    }
}
