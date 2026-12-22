//! E2 covers the two native continuation owners. Keep the canonical E1
//! observations independent and exercise the same descriptors again here.
mod boundaries;
mod lifecycle;
mod proof;
mod public;
mod replay;
mod roles;
mod routes;

pub(in crate::oracle) use roles::require_roles;

const COMPOUND: &str = "CompoundExpression";
const OPERATIONS: &[(&str, &str)] = &[
    (COMPOUND, "eval_compound_expression"),
    ("Fold", "fold"),
    ("FoldList", "fold_list"),
    ("FoldPair", "fold_pair"),
    ("FoldWhile", "fold_while"),
    ("SequenceFold", "sequence_fold"),
    ("SequenceFoldList", "sequence_fold_list"),
    ("Nest", "nest"),
    ("NestList", "nest_list"),
    ("NestWhile", "nest_while"),
    ("NestWhileList", "nest_while_list"),
    ("FixedPoint", "fixed_point"),
    ("FixedPointList", "fixed_point_list"),
];

#[cfg(test)]
mod role_controls;
