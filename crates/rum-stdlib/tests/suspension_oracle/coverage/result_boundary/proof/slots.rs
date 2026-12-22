//! G13 is the existing bridge. No sample value, projected Option or
//! caller-chosen codec is a witness for the expression being matched.
use super::source::{Unit, digest};
use quote::quote;

pub(super) const REGISTRY: &str = "R/suspension/typed/registry.rs";
pub(super) const CHANNEL: &str = "R/suspension/typed/channel.rs";
pub(super) const WITNESS: &str = "R/suspension/typed/witness.rs";
pub(super) const ACTION: &str = "R/suspension/typed/action.rs";

pub(super) fn codec(unit: &Unit) -> Result<(), String> {
    // Codec marker impls have no function location. Bind their imports
    // here and their actual transport targets in the lowered policies.
    if digest(&unit.scope) != "93a95985d9f57b9aeddac9b15eef4881f2f1d68cfc3f64bf278e985851954e86" {
        return Err("codec bindings".into());
    }
    for item in [
        quote!(impl Codec for Expr {type Mode = ValueMode;}),
        quote!(impl SlotValue for Expr {}),
        quote!(impl Codec for Option<Expr> { type Mode = LegacyMode; }),
        quote!(impl SlotValue for Option<Expr> {}),
        quote!(impl Codec for CompiledMatchOutcome { type Mode = LegacyMode; }),
        quote!(impl SlotValue for CompiledMatchOutcome {}),
    ] {
        if unit
            .implementations
            .iter()
            .filter(|s| **s == item.to_string())
            .count()
            != 1
        {
            return Err(format!("Expr transport {item}"));
        }
    }
    Ok(())
}

pub(super) fn channel(u: &Unit) -> Result<(), String> {
    u.exact(
        "ValueMode::encode",
        quote! {
            fn encode(value: Expr, _: CodecKey) -> Slot {
                Slot::Value(value)
            }
        },
        "Value slot",
    )?;
    u.exact(
        "ValueMode::decode",
        quote! {
            fn decode(slot: Slot, _: CodecKey) -> Result<Expr, Slot> {
                match slot {
                    Slot::Value(value) => Ok(value),
                    other => Err(other),
                }
            }
        },
        "reject state slot",
    )
}

pub(super) fn witness(u: &Unit) -> Result<(), String> {
    u.exact(
        "slot_witness",
        quote! {
            pub fn slot_witness<I: SlotValue>(_: &Result<I, EvalError>) -> SlotWitness<I> {
                SlotWitness { proof: PhantomData }
            }
        },
        "live input type",
    )?;
    u.exact(
        "SlotWitness<I>::suspend",
        quote! {
            pub fn suspend<F: TypedFrame<Input = I>>(
                self, session: &mut Session, request: RuntimeInputRequest, frame: F,
            ) -> Result<F::Output, EvalError> {
                session.insert_typed_suspension_frame(frame);
                Err(EvalError::InputRequired { request })
            }
        },
        "Continue typed installation",
    )
}

pub(super) fn action(u: &Unit) -> Result<(), String> {
    u.exact(
        "TypedAction<O>::complete",
        quote! {
            pub fn complete(result: Result<O, EvalError>) -> Self {
                Self {
                    inner: Action::Complete(result.map(|value| encode(value, CodecKey::new()))),
                    output: PhantomData,
                }
            }
        },
        "Boundary encode completion",
    )?;
    u.exact(
        "TypedAction<O>::evaluate",
        quote! {
            pub fn evaluate<F: TypedFrame<Input = Expr, Output = O>>(expr: Expr, next: F) -> Self {
                Self {
                    inner: Action::Evaluate { expr, next: erase(next), },
                    output: PhantomData,
                }
            }
        },
        "Continue same output",
    )
}
