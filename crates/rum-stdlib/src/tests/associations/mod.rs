use crate::install_core;
use rum_runtime::Session;

fn core_session() -> Session {
    let mut session = Session::new();
    install_core(&mut session);
    session
}

#[test]
fn canonical_association_literals_answer_inertly_and_preserve_fallbacks() {
    for (source, expected) in [
        ("<||>", "Association[]"),
        ("<|a -> 1, b -> 2|>", "Association[Rule[a, 1], Rule[b, 2]]"),
        (
            "<|a -> <|x -> 1, y -> 2|>, b -> 3|>",
            "Association[Rule[a, Association[Rule[x, 1], Rule[y, 2]]], Rule[b, 3]]",
        ),
        ("<|a -> 1, a -> 2|>", "Association[Rule[a, 2]]"),
        ("Association[{a -> 1}]", "Association[Rule[a, 1]]"),
        ("x = 5; <|a -> x|>", "Association[Rule[a, 5]]"),
        ("x = 5; <|x -> 1|>", "Association[Rule[5, 1]]"),
        (
            "<|a -> 1 + 2, b -> {3, 4}|>",
            "Association[Rule[a, 3], Rule[b, List[3, 4]]]",
        ),
        ("<|a :> 1 + 2|>", "Association[RuleDelayed[a, Plus[1, 2]]]"),
    ] {
        let mut session = core_session();
        assert_eq!(
            session.eval_text(source).unwrap().value.to_string(),
            expected,
            "{source}"
        );
    }
}

mod association_part_cursor;
mod associations;
mod associations_aggregate_diagnostics;
mod associations_basic_diagnostics;
mod associations_key_arity_diagnostics;
mod associations_key_diagnostics;
mod associations_key_reshape;
mod associations_key_sets;
mod associations_key_sort;
mod associations_key_value_pattern;
mod associations_missing_diagnostics;
mod associations_mutation;
mod associations_mutation_definition_fallback;
mod associations_mutation_diagnostics;
mod associations_mutation_operator_forms;
mod associations_mutation_surface;
mod associations_part2;
mod associations_set_lvalue;
mod held_update;
mod join_across;
mod part_assignment;
mod replace_at;
mod replace_part;
