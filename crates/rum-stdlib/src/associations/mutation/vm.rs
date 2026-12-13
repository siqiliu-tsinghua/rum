use super::*;

pub(crate) fn vm_association_stage(
    s: &mut Session,
    name: Symbol,
    args: &SharedArgs,
    stage: rum_runtime::kernel_api::vm_prepared::AssociationStage,
) -> Result<Option<Expr>, EvalError> {
    use rum_runtime::kernel_api::vm_prepared::AssociationStage;
    let [target, spec] = args.as_ref() else {
        return Err(EvalError::VmError("invalid association operands".into()));
    };
    let op = if name.is_system_name("AssociateTo") {
        AssociationPartMutationOperation::AssociateTo
    } else {
        AssociationPartMutationOperation::KeyDropFrom
    };
    let head = system_expr(op.name());
    // A selected user definition may protect its owner during the read.
    // Check the canonical target both before entry and at commit. KeyDropFrom
    // instead reports Set::write after a successful read in its own finisher.
    if let AssociationStage::BeforeRead(prepared) | AssociationStage::Store(prepared, _) = &stage {
        if name.is_system_name("AssociateTo") {
            if let Some(owner) = s.protected_or_known_prepared_definition_target_symbol(prepared) {
                s.push_message(
                    "AssociateTo",
                    "wrsym",
                    format!("Symbol {owner} is Protected."),
                );
                return Ok(Some(Expr::call_with_shared_args(head, args.clone())));
            }
        }
    }
    match stage {
        AssociationStage::Validate => {
            // These native branches are terminal: validation, plain symbol
            // mutation and literal diagnostics do not evaluate guest code.
            if (name.is_system_name("AssociateTo")
                && parse_association_update_spec_forms(spec).is_none())
                || s.normalize_symbol_target_expr(target, true).is_some()
                || is_non_symbol_atom(target)
                || (name.is_system_name("KeyDropFrom")
                    && (association_entries_from_expr(target).is_some()
                        || rule_list_entries_from_expr(target).is_some()
                        || parse_association_entry_form(target).is_some()))
            {
                return match op {
                    AssociationPartMutationOperation::AssociateTo => {
                        eval_associate_to(s, &head, args)
                    }
                    AssociationPartMutationOperation::KeyDropFrom => {
                        eval_key_drop_from(s, &head, args)
                    }
                }
                .map(Some);
            }
            Ok(None)
        }
        AssociationStage::BeforeRead(_) => Ok(None),
        AssociationStage::Store(prepared, value) => match op {
            AssociationPartMutationOperation::AssociateTo => {
                finish_associate_to_value(s, args.clone(), prepared, value)
            }
            AssociationPartMutationOperation::KeyDropFrom => {
                finish_key_drop_from_value(s, args.clone(), prepared, value)
            }
        }
        .map(Some),
        AssociationStage::Part(owner, selectors) => finish_held_association_part_mutation(
            s,
            op,
            target.clone(),
            owner,
            selectors,
            spec.clone(),
        )
        .map(Some),
    }
}
