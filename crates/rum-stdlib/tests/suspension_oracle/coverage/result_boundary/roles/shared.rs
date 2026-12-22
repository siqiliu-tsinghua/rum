//! These machine and leaf roles are shared with the two pilot owners. Keep
//! the E1 type, lifecycle and phase identities independent of the TSV files.
use super::{ORDINARY, Row, unique};

const SHARED: &str = "Middle,Twice,Decline,Error,AlreadyResumed,Nested";
const ADAPTERS: &str = "crates/rum-runtime/src/runtime/builtin_adapters.rs";
const INSTALLER: &str = "crates/rum-runtime/src/runtime/builtin_catalog/scoping.rs";

pub(super) fn inputs(catalog: &[Row]) -> Result<(), String> {
    let by_name = unique(catalog.iter())?;
    for (name, handler, ids) in [
        (
            "System`Input",
            "builtin_input",
            "Input.parsedAnswer,Input.request",
        ),
        (
            "System`InputString",
            "builtin_input_string",
            "InputString.request",
        ),
    ] {
        let row = by_name.get(name).ok_or_else(|| format!("missing {name}"))?;
        if row[1..10]
            != [
                "always",
                "core",
                "Ordinary",
                "Evaluator.callPreparation",
                INSTALLER,
                ADAPTERS,
                handler,
                "GuestEntries",
                ids,
            ]
        {
            return Err(format!("shared binding {name}"));
        }
    }
    Ok(())
}

pub(super) const IDS: &[&str] = &[
    "Evaluator.callPreparation",
    "Evaluator.defaultFallback",
    "Input.request",
    "Input.parsedAnswer",
    "InputString.request",
];

pub(super) fn bind(id: &str, row: &Row) -> Result<(&'static str, &'static str), String> {
    let (owner, role, file, method, policy, ids, variants, lifecycle, family) = match id {
        "Evaluator.callPreparation" => (
            "@evaluator",
            "callPreparation",
            "crates/rum-runtime/src/runtime/vm/guest/mod.rs",
            "prepare_arguments",
            "Frame",
            "primary.preparation",
            SHARED,
            "Frame::Code/Frame::Prepared",
            "evaluator",
        ),
        "Evaluator.defaultFallback" => (
            "@evaluator",
            "directDefaultFallback",
            "crates/rum-runtime/src/runtime/definitions/application/default_values.rs",
            "try_apply_direct_default_value",
            "Frame",
            "Evaluator.defaultFallback,Evaluator.defaultFallback.cross,Evaluator.defaultFallback.body",
            SHARED,
            "DirectDefaultFallback",
            "evaluator",
        ),
        "Input.request" => (
            "System`Input",
            "request",
            ADAPTERS,
            "builtin_input",
            "Frame",
            "Input.request",
            ORDINARY,
            "request",
            "scoping",
        ),
        "Input.parsedAnswer" => (
            "System`Input",
            "parsedAnswer",
            ADAPTERS,
            "builtin_input",
            "Frame",
            "Input.parsedAnswer",
            ORDINARY,
            "parsedAnswer",
            "scoping",
        ),
        "InputString.request" => (
            "System`InputString",
            "request",
            ADAPTERS,
            "builtin_input_string",
            "Tail",
            "InputString.request",
            ORDINARY,
            "request",
            "scoping",
        ),
        _ => return Err(format!("unknown shared role {id}")),
    };
    let tag = if family == "scoping" {
        format!("{file}#{method}#{lifecycle}")
    } else {
        lifecycle.into()
    };
    if row[1..]
        != [
            owner, role, file, method, policy, ids, variants, &tag, family, "always",
        ]
    {
        return Err(format!("shared {id}"));
    }
    Ok((ids, variants))
}
