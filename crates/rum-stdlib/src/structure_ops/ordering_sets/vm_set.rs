use super::*;
use crate::vm_cursors::options;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

pub(crate) fn start(s: &mut Session, owner: OptionConsumer, args: SharedArgs) -> library::Result {
    if args.is_empty() {
        let n = owner.symbol_name();
        return Ok(Next::Done(if n == "Union" {
            Expr::call(system_expr("List"), Vec::new())
        } else {
            s.invalid_call_with_message(
                n,
                &args,
                "argm",
                format!("{n} called with 0 arguments; 1 or more arguments are expected."),
            )
        }));
    }
    let (_, explicit) = split_same_test_options(&args, 1);
    options::read(s, owner, args.clone(), explicit.iter())
}

pub(crate) fn finish_options(
    s: &mut Session,
    owner: OptionConsumer,
    args: SharedArgs,
    opts: &[Expr],
) -> library::Result {
    let n = owner.symbol_name();
    let (data, _) = split_same_test_options(&args, 1);
    if owner == OptionConsumer::Union {
        enforce_union_memory_constraint(s, data)?;
    }
    let (head, mut groups) = match same_head_argument_groups(s, n, data) {
        Ok(parts) => parts,
        Err(value) => return Ok(Next::Done(value)),
    };
    let (mut scan, kind) = match owner {
        OptionConsumer::Union => (
            groups.into_iter().flatten().collect(),
            SetOperationKind::Union,
        ),
        OptionConsumer::Intersection => {
            (groups.remove(0), SetOperationKind::Intersection { groups })
        }
        OptionConsumer::Complement => (
            groups.remove(0),
            SetOperationKind::Complement {
                excluded: groups.into_iter().flatten().collect(),
            },
        ),
        _ => return Err(invalid()),
    };
    if let Some(same_test) = options::same_test(opts).cloned() {
        scan.sort_by(compare_structural_order);
        return Ok(Next::Run(Box::new(SetSameTestState {
            expr_head: head,
            same_test,
            scan,
            index: 0,
            kept: Vec::new(),
            kind,
            candidate: None,
            phase: SetSameTestPhase::Scan,
        })));
    }
    let mut items = sorted_unique_exprs(scan);
    match kind {
        SetOperationKind::Union => (),
        SetOperationKind::Complement { excluded } => {
            let mut membership = AdaptiveSetMembership::new(&excluded);
            items.retain(|e| !membership.contains(e));
        }
        SetOperationKind::Intersection { groups } => {
            for group in &groups {
                let mut membership = AdaptiveSetMembership::new(group);
                items.retain(|e| membership.contains(e));
            }
        }
    }
    Ok(Next::Done(Expr::call(head, items)))
}

fn invalid() -> EvalError {
    EvalError::VmError("invalid set comparison cursor".into())
}
impl Cursor for SetSameTestState {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(value) = answer {
            advance_set_same_test_after_value(&mut self, &value);
        }
        let other = match self.phase {
            SetSameTestPhase::Scan => {
                let Some(e) = self.scan.get(self.index) else {
                    return Ok(Next::Done(Expr::call(self.expr_head, self.kept)));
                };
                self.candidate = Some(e.clone());
                if self.kept.is_empty() {
                    begin_set_same_test_membership(&mut self);
                } else {
                    self.phase = SetSameTestPhase::Deduplicate { kept_index: 0 };
                }
                None
            }
            SetSameTestPhase::Deduplicate { kept_index } => match self.kept.get(kept_index) {
                Some(e) => Some(e.clone()),
                None => {
                    begin_set_same_test_membership(&mut self);
                    None
                }
            },
            SetSameTestPhase::Intersection {
                group_index,
                item_index,
            } => {
                let SetOperationKind::Intersection { groups } = &self.kind else {
                    return Err(invalid());
                };
                match groups.get(group_index) {
                    None => {
                        finish_set_same_test_candidate(&mut self, true);
                        None
                    }
                    Some(group) => match group.get(item_index) {
                        None => {
                            finish_set_same_test_candidate(&mut self, false);
                            None
                        }
                        Some(e) => Some(e.clone()),
                    },
                }
            }
            SetSameTestPhase::Complement { excluded_index } => {
                let SetOperationKind::Complement { excluded } = &self.kind else {
                    return Err(invalid());
                };
                match excluded.get(excluded_index) {
                    Some(e) => Some(e.clone()),
                    None => {
                        finish_set_same_test_candidate(&mut self, true);
                        None
                    }
                }
            }
        };
        Ok(match other {
            Some(e) => Next::Call(
                Expr::call(
                    self.same_test.clone(),
                    vec![self.candidate.clone().ok_or_else(invalid)?, e],
                ),
                self,
            ),
            None => Next::Run(self),
        })
    }

    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(
            self.scan.capacity() + self.kept.capacity(),
            size_of::<Expr>(),
        );
        match &self.kind {
            SetOperationKind::Union => (),
            SetOperationKind::Complement { excluded } => {
                v.visit_vm_capacity(excluded.capacity(), size_of::<Expr>())
            }
            SetOperationKind::Intersection { groups } => {
                v.visit_vm_capacity(groups.capacity(), size_of::<Vec<Expr>>());
                for g in groups {
                    v.visit_vm_capacity(g.capacity(), size_of::<Expr>());
                }
            }
        }
    }
}
