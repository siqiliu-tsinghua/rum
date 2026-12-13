use super::*;
use crate::runtime::vm::prepared::{Children, Visit};

pub(in crate::runtime) fn vm_contains_pattern(expr: &Expr) -> bool {
    definition_lhs_contains_pattern_syntax(expr)
}

pub(in crate::runtime) fn vm_definition_children(
    head: &Expr,
    len: usize,
    visit: Visit,
) -> Children {
    let region = match visit {
        Visit::Definition => DefinitionLhsRegion::Root,
        Visit::Raw => DefinitionLhsRegion::RawPattern,
        _ => DefinitionLhsRegion::ActivePattern,
    };
    match definition_lhs_syntax_call_plan(head, len, region) {
        DefinitionLhsSyntaxCallPlan::Opaque => Children::Hold,
        DefinitionLhsSyntaxCallPlan::Ordinary
            if matches!(region, DefinitionLhsRegion::RawPattern) =>
        {
            Children::Structural {
                head: Visit::Raw,
                args: vec![Visit::Raw; len],
            }
        }
        DefinitionLhsSyntaxCallPlan::Ordinary => Children::Ordinary,
        DefinitionLhsSyntaxCallPlan::Structural {
            mut selection,
            child_region,
        } => {
            let mode = if matches!(child_region, DefinitionLhsRegion::RawPattern) {
                Visit::Raw
            } else {
                Visit::Pattern
            };
            let mut head = Visit::Literal;
            let mut args = vec![Visit::Literal; len];
            while let Some(source) = selection.next(len) {
                match source {
                    DefinitionLhsStructuralSource::Head => head = mode,
                    DefinitionLhsStructuralSource::Argument(i) => args[i] = mode,
                }
            }
            Children::Structural { head, args }
        }
    }
}

impl Session {
    pub(in crate::runtime) fn vm_prepared_definition(&self, lhs: Expr) -> PreparedDefinitionLhs {
        PreparedDefinitionLhs::new(self, lhs, None)
    }

    pub(in crate::runtime) fn vm_commit_definition(
        &mut self,
        op: Symbol,
        args: SharedArgs,
        tag: Option<Symbol>,
        lhs: Expr,
        rhs: Option<Expr>,
    ) -> Result<Expr, EvalError> {
        if matches!(
            op.name(),
            "TagSet" | "TagSetDelayed" | "UpSet" | "UpSetDelayed"
        ) {
            self.vm_check_upvalue(tag, &lhs)?;
        }
        let prepared = self.vm_prepared_definition(lhs);
        match (op.name(), tag, rhs) {
            ("Set" | "SetDelayed", None, Some(rhs)) => self.finish_prepared_definition_assignment(
                prepared,
                rhs,
                op.is_system_name("SetDelayed"),
            ),
            ("Unset", None, None) => self.finish_prepared_unset(prepared, args[0].clone()),
            ("TagSet" | "TagSetDelayed", Some(tag), Some(rhs)) => self.finish_prepared_tag_set(
                prepared,
                tag,
                args,
                rhs,
                op.is_system_name("TagSetDelayed"),
            ),
            ("TagUnset", Some(tag), None) => self.finish_prepared_tag_unset(prepared, tag, args),
            ("UpSet" | "UpSetDelayed", None, Some(rhs)) => {
                self.finish_prepared_up_set(prepared, rhs, op.is_system_name("UpSetDelayed"))
            }
            _ => Err(EvalError::VmError(
                "invalid prepared definition return slots".into(),
            )),
        }
    }
}
