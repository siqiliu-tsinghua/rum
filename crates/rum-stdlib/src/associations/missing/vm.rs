//! Finite target traversal. Each parent owns its completed prefix and
//! reversed, unvisited suffix. A delayed entry survives its predicate
//! unchanged, even if its value is evaluated in several segments.
use super::*;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
struct Target {
    scan: DeleteMissingDepth,
    stack: Vec<Branch>,
}

#[derive(FrameRootTrace)]
enum Branch {
    List {
        level: usize,
        rest: Vec<Expr>,
        kept: Vec<Expr>,
    },
    Association {
        level: usize,
        rest: Vec<AssociationEntryForm>,
        kept: Vec<AssociationEntryForm>,
        pending: Option<AssociationEntryForm>,
    },
}

pub(crate) fn delete_missing(s: &mut Session, args: SharedArgs) -> library::Result {
    // Only a finite, well-formed target scan can demand a delayed value.
    // Other modes construct wrappers or report diagnostics locally.
    let target = match args.as_ref() {
        [source, depth, within] => Some((
            source,
            parse_delete_missing_positive_depth(depth),
            parse_delete_missing_scan_depth(within),
        )),
        _ => None,
    };
    if let Some((source, Some(level @ DeleteMissingDepth::Finite(n)), Some(scan))) = target {
        enforce_delete_missing_memory_constraint(
            s,
            source,
            DeleteMissingMode::Target { level, scan },
        )?;
        let Some(root) = Branch::new(source, n) else {
            return Ok(Next::Done(s.invalid_call_with_message(
                "DeleteMissing",
                &args,
                "invrp",
                invalid_association_or_list_message(source),
            )));
        };
        return Ok(Next::Run(Box::new(Target {
            scan,
            stack: vec![root],
        })));
    }
    eval_delete_missing(s, &system_expr("DeleteMissing"), &args).map(Next::Done)
}

fn missing_entry() -> EvalError {
    EvalError::VmError("invalid DeleteMissing result slot".into())
}

impl Branch {
    fn new(source: &Expr, level: usize) -> Option<Self> {
        if let Some(items) = list_items(source) {
            return Some(Self::List {
                level,
                rest: items.iter().rev().cloned().collect(),
                kept: Vec::new(),
            });
        }
        let mut rest = association_entry_forms_from_expr(source)?;
        rest.reverse();
        Some(Self::Association {
            level,
            rest,
            kept: Vec::new(),
            pending: None,
        })
    }

    fn attach(&mut self, value: Expr) -> Result<(), EvalError> {
        match self {
            Self::List { kept, .. } => kept.push(value),
            Self::Association { pending, kept, .. } => {
                let mut entry = pending.take().ok_or_else(missing_entry)?;
                entry.value = value;
                kept.push(entry);
            }
        }
        Ok(())
    }

    fn finish(self) -> Expr {
        match self {
            Self::List { kept, .. } => Expr::call(system_expr("List"), kept),
            Self::Association { kept, .. } => render_association_entry_forms_preserving_heads(kept),
        }
    }
}

impl Cursor for Target {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        let node = self.stack.last_mut().ok_or_else(missing_entry)?;
        let scan = self.scan;
        match node {
            Branch::List { level, rest, kept } => {
                if let Some(item) = rest.pop() {
                    if *level == 1 {
                        if !rule_like_expr_has_missing_value(&item)
                            && !contains_missing_within(&item, scan)
                        {
                            kept.push(item);
                        }
                    } else if let Some(child) = Branch::new(&item, *level - 1) {
                        self.stack.push(child);
                    } else {
                        kept.push(item);
                    }
                    return Ok(Next::Run(self));
                }
            }
            Branch::Association {
                level,
                rest,
                kept,
                pending,
            } => {
                if let Some(entry) = pending.take() {
                    let value = answer.ok_or_else(missing_entry)?;
                    if !is_missing_expr(&value) && !contains_missing_within(&value, scan) {
                        kept.push(entry);
                    }
                }
                if let Some(mut entry) = rest.pop() {
                    if is_missing_expr(&entry.value) {
                        return Ok(Next::Run(self));
                    }
                    if *level == 1 {
                        if entry.delayed {
                            let predicate = entry.value.clone();
                            *pending = Some(entry);
                            return Ok(Next::Call(predicate, self));
                        }
                        if !contains_missing_within(&entry.value, scan) {
                            kept.push(entry);
                        }
                    } else if entry.delayed {
                        entry.value = delete_missing_delayed_wrapper(
                            entry.value,
                            DeleteMissingMode::Target {
                                level: DeleteMissingDepth::Finite(*level - 1),
                                scan,
                            },
                        );
                        kept.push(entry);
                    } else if let Some(child) = Branch::new(&entry.value, *level - 1) {
                        *pending = Some(entry);
                        self.stack.push(child);
                    } else {
                        kept.push(entry);
                    }
                    return Ok(Next::Run(self));
                }
            }
        }
        let value = self.stack.pop().ok_or_else(missing_entry)?.finish();
        if let Some(parent) = self.stack.last_mut() {
            parent.attach(value)?;
            Ok(Next::Run(self))
        } else {
            Ok(Next::Done(value))
        }
    }

    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.stack.capacity(), size_of::<Branch>());
        for node in &self.stack {
            match node {
                Branch::List { rest, kept, .. } => {
                    v.visit_vm_capacity(rest.capacity() + kept.capacity(), size_of::<Expr>())
                }
                Branch::Association { rest, kept, .. } => v.visit_vm_capacity(
                    rest.capacity() + kept.capacity(),
                    size_of::<AssociationEntryForm>(),
                ),
            }
        }
    }
}
