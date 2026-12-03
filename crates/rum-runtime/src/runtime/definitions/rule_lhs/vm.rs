use super::*;

pub(in crate::runtime) fn vm_rule_children(
    head: &Expr,
    args: &SharedArgs,
) -> crate::runtime::vm::prepared::Children {
    use crate::runtime::vm::prepared::{Children, Visit};
    let pattern = matcher_pattern_head(head);
    if rule_lhs_inert_pattern(pattern, args) {
        return Children::Hold;
    }
    let (head, children) = match rule_lhs_policy(pattern, args.len()) {
        RuleLhsPolicy::NamedInner => (Visit::Literal, vec![Visit::Literal, Visit::StructuralRule]),
        RuleLhsPolicy::FirstOperand => {
            (Visit::Literal, vec![Visit::StructuralRule, Visit::Literal])
        }
        RuleLhsPolicy::BlankArguments => (Visit::Literal, vec![Visit::Eval; args.len()]),
        RuleLhsPolicy::WrapperArguments => {
            (Visit::Literal, vec![Visit::StructuralRule; args.len()])
        }
        RuleLhsPolicy::OrdinaryCall => (Visit::Rule, vec![Visit::Rule; args.len()]),
    };
    Children::Structural {
        head,
        args: children,
    }
}
