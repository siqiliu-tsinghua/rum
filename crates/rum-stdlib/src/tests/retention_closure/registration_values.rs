//! The host retains an immutable installer plan outside Session. The stage
//! receives copies through the two trusted installers and owns its markers.
use super::{
    model::{Field, ast, tokens, type_text},
    resolve, source,
};
use syn::visit::{self, Visit};

const PLAN: &str = "rum_runtime::runtime::vm::routes::registrations::system_values::SystemValues";

fn value_fields(fields: &[Field]) -> bool {
    let expected = [
        ("own", "Vec<(Symbol, Expr)>"),
        ("defaults", "Vec<(Expr, Expr)>"),
    ];
    fields.len() == expected.len()
        && fields.iter().zip(expected).all(|(field, (name, ty))| {
            !field.conditional && field.name == name && tokens(&field.ty()) == type_text(ty)
        })
}

#[derive(Default)]
struct Replay(Vec<String>);

impl<'ast> Visit<'ast> for Replay {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let receiver = tokens(&call.receiver);
        if receiver == "stage"
            || (receiver == "stage . installed_system_down_values" && call.method == "insert")
        {
            self.0.push(tokens(call));
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn replay_calls(body: &syn::Block) -> bool {
    let mut calls = Replay::default();
    calls.visit_block(body);
    calls.0
        == [
            "stage.install_system_own_value(owner.name(), value.clone())",
            "stage.install_system_down_value(trusted_default::<VERSION>(lhs)?, rhs.clone())",
            "stage.installed_system_down_values.insert(owner, self.defaults.clone())",
            "stage.refresh_memory_owner(MemoryOwner::InstalledSystemDownValues)",
        ]
        .map(|s| tokens(&ast::<syn::Expr>(s)))
}

#[test]
fn snapshot_registration_values_and_typed_replay_are_pinned() {
    let source = source::production();
    let [plan] = source.types[PLAN].as_slice() else {
        panic!("expected one registration value plan");
    };
    assert!(!plan.conditional && value_fields(&plan.fields));
    let apply = resolve::function(source, &format!("{PLAN}::apply")).unwrap();
    assert!(replay_calls(&apply.body()));

    let mut fields = plan.fields.clone();
    fields[0].ty = type_text("Vec<(Symbol, SymbolDefinition)>");
    assert!(!value_fields(&fields));
    for name in [
        "install_system_own_value",
        "install_system_down_value",
        "insert",
        "refresh_memory_owner",
    ] {
        assert_eq!(apply.body.matches(name).count(), 1);
        let mutated = apply.body.replace(name, "other");
        assert!(!replay_calls(&ast(&mutated)), "unobserved change to {name}");
    }
}
