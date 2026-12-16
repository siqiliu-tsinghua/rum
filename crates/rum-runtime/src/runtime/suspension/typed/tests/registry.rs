use super::super::channel::{Codec, LegacyCodec, LegacyMode, ValueMode};
use super::super::registry::*;
use super::*;
use crate::runtime::eval_call_prepare::prepared_slot_finalizer_fixture;

#[test]
fn registry_modes_are_fixed_per_slot_type() {
    fn value<T: SlotValue + Codec<Mode = ValueMode>>() {}
    fn legacy<T: SlotValue + Codec<Mode = LegacyMode>>() {}
    value::<Expr>();
    legacy::<Option<Expr>>();
    legacy::<Vec<Expr>>();
    legacy::<Vec<SymbolExprMap>>();
    legacy::<Option<Vec<Expr>>>();
    legacy::<Option<Vec<RewriteRuleInfo>>>();
    legacy::<Option<CasesLevelSpec>>();
    legacy::<bool>();
    legacy::<String>();
    legacy::<CompiledMatchOutcome>();
    legacy::<CasesTraversalResolution>();
    legacy::<TraversalWithoutLimitResolution>();
    legacy::<CasesCollectionOutcome>();
    legacy::<PositionCollectionOutcome>();
    legacy::<DeleteCasesOutcome>();
    legacy::<TraversalCountOutcome>();
    legacy::<ReplaceOutcome>();
    legacy::<ReplaceAllTraversalOutcome>();
    legacy::<Vec<ReplacePartTarget>>();
    legacy::<EvalCapturedOutcome>();
    legacy::<PreparedCallArguments>();
    legacy::<EvaluatedPartSelectors>();
}

#[test]
fn prepared_arguments_roundtrip_and_match_the_existing_finalizer_wire() {
    let mut session = crate::runtime::test_builtins::session_with_test_control_builtins();
    use crate::runtime::kernel_api::PreparedDefinitionLhsContinuation;
    // Feed the real prepared-definition receiver through the historical
    // finalizer and pin every field to the captured pre-cut wire.
    for (source, count, restored, expected) in [
        (
            "f[]",
            0,
            false,
            "InternalContinuationPreparedCallArguments[List[], List[]]",
        ),
        (
            "f[one, two]",
            2,
            false,
            "InternalContinuationPreparedCallArguments[List[one, two], List[]]",
        ),
        (
            "f[Unevaluated[kept], two]",
            2,
            true,
            "InternalContinuationPreparedCallArguments[List[kept, two], List[InternalContinuationUnevaluatedRestore[0, Unevaluated[kept]]]]",
        ),
        (
            "f[Sequence[one, two], three]",
            3,
            false,
            "InternalContinuationPreparedCallArguments[List[one, two, three], List[]]",
        ),
        (
            "f[Sequence[], Unevaluated[kept], Sequence[one, two]]",
            3,
            true,
            "InternalContinuationPreparedCallArguments[List[kept, one, two], List[InternalContinuationUnevaluatedRestore[0, Unevaluated[kept]]]]",
        ),
    ] {
        let lhs = session.lower_text(source).unwrap();
        let captured = session
            .prepare_definition_lhs_for_consumer(
                lhs,
                PreparedDefinitionLhsContinuation::new(
                    |_, lhs, _| Ok(prepared_slot_finalizer_fixture(&lhs.slot_fixture())),
                    Default::default(),
                ),
            )
            .unwrap();
        assert_eq!(captured.to_string(), expected, "{source}");
        let prepared = PreparedCallArguments::old_decode(captured, CodecKey::new()).unwrap();
        assert_eq!(prepared.evaluated_args.len(), count, "{source}");
        assert_eq!(prepared.unevaluated_restore.is_some(), restored, "{source}");
        let expected_args = prepared.evaluated_args.clone();
        let expected_restore = prepared
            .unevaluated_restore
            .as_ref()
            .map(|plan| (plan.prepared_args.clone(), plan.wrappers.clone()));
        let old_finalizer_wire = prepared_slot_finalizer_fixture(&prepared);
        let wire = prepared.old_encode(CodecKey::new());
        assert_eq!(wire, old_finalizer_wire, "{source}");
        let decoded = PreparedCallArguments::old_decode(wire, CodecKey::new()).unwrap();
        assert_eq!(decoded.evaluated_args, expected_args, "{source}");
        let actual_restore = decoded
            .unevaluated_restore
            .map(|plan| (plan.prepared_args, plan.wrappers));
        assert_eq!(actual_restore, expected_restore, "{source}");
    }
    assert!(
        matches!(decode::<PreparedCallArguments>(Slot::Value(Expr::string("not a prepared call")), CodecKey::new()), Err(Slot::Value(expr)) if expr == Expr::string("not a prepared call"))
    );
}

#[test]
fn legacy_provider_retains_existing_leniency_and_wire() {
    use crate::runtime::suspension::ContinuationValue;
    for expr in [
        Expr::string("arbitrary"),
        Expr::call(crate::runtime::system_expr("List"), vec![]),
    ] {
        let old = <Option<Expr> as ContinuationValue>::from_continuation_expr(expr.clone());
        let new = decode::<Option<Expr>>(Slot::Value(expr), CodecKey::new())
            .ok()
            .unwrap();
        assert_eq!(new, old);
    }
    let input = Some(Expr::string("value"));
    let old = input.clone().into_continuation_expr();
    assert!(matches!(encode(input, CodecKey::new()), Slot::Value(expr) if expr == old));
}
