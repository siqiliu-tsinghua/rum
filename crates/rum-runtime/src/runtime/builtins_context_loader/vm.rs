//! Internal Needs/Get edges skip call preparation. Keep their completions on
//! the same VM stack as the user expression that triggered the load.
use super::*;
use crate::runtime::session::guest_loading::FileCursor;
use crate::runtime::vm::scope::{Next, Retirement};

pub const FAMILY: &[&str] = &["BeginPackage", "DeclarePackage", "Get", "Needs"];

pub(in crate::runtime) enum Request {
    Get(String),
    Needs(String),
}

impl Request {
    pub(in crate::runtime) fn start(self, s: &mut Session) -> Result<Next, EvalError> {
        match self {
            Self::Get(spec) => s.vm_get(&[Expr::string(spec)]),
            Self::Needs(context) => s.vm_needs(&[Expr::string(context)]),
        }
    }
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Loader {
    Dependencies(BeginPackageDependencyFrame),
    Needs(NeedsLoadConfig),
    Stub(Symbol),
}

impl Loader {
    pub(in crate::runtime) fn resume(
        self,
        s: &mut Session,
        result: Result<Expr, EvalError>,
    ) -> Result<Next, EvalError> {
        match self {
            Self::Dependencies(mut state) => {
                if s.finish_begin_package_dependency(&mut state, result)? {
                    Ok(dependencies(s, state))
                } else {
                    Ok(Next::Return(system_expr("$Failed")))
                }
            }
            Self::Needs(config) => s.finish_guest_needs(&config, result).map(Next::Return),
            Self::Stub(symbol) => {
                let value = result?;
                if !s.capability_policy.allows(Capability::FileRead) {
                    return Ok(Next::Return(value));
                }
                let original = Expr::Atom(Atom::Symbol(symbol));
                match crate::runtime::vm::guest::own_value(s, symbol)? {
                    Some(body) if body != original => Ok(Next::OwnValue(symbol, body)),
                    _ => Ok(Next::Return(original)),
                }
            }
        }
    }

    pub(in crate::runtime) fn retirement(&self) -> Option<Retirement> {
        match self {
            Self::Dependencies(state) => Some(Retirement::BeginPackage(state.rollback.clone())),
            _ => None,
        }
    }

    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Dependencies(state) => {
                v.visit_vm_capacity(state.config.dependencies.capacity(), size_of::<String>());
                v.visit_vm_capacity(state.config.target_context.capacity(), 1);
                for context in &state.config.dependencies {
                    v.visit_vm_capacity(context.capacity(), 1);
                }
            }
            Self::Needs(config) => {
                v.visit_vm_capacity(config.context.capacity() + config.load_spec.capacity(), 1)
            }
            Self::Stub(_) => (),
        }
    }
}

fn dependencies(s: &mut Session, state: BeginPackageDependencyFrame) -> Next {
    if let Some(dep) = state.config.dependencies.get(state.dependency) {
        Next::Load(
            Request::Needs(dep.clone()),
            Box::new(Loader::Dependencies(state)),
        )
    } else {
        s.context_path =
            begin_package_context_path(&state.config.target_context, &state.config.dependencies);
        s.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::ContextPath);
        Next::Return(state.begin_result)
    }
}

impl Session {
    pub(in crate::runtime) fn vm_begin_package(
        &mut self,
        args: &[Expr],
    ) -> Result<Next, EvalError> {
        let Ok(config) = self.compile_begin_package_call_from_resolved_args(args) else {
            return self.eval_begin_package(args).map(Next::Return);
        };
        let context_depth = self.context_stack.len();
        let package_count = self.loaded_packages.len();
        let begin_result = self.begin_package_context(config.target_context.clone());
        let rollback = BeginPackageRollback {
            frame: self.context_stack[context_depth].clone(),
            context_depth,
            package_count,
        };
        Ok(dependencies(
            self,
            BeginPackageDependencyFrame {
                config: Arc::new(config),
                dependency: 0,
                begin_result,
                rollback,
            },
        ))
    }

    pub(in crate::runtime) fn vm_needs(&mut self, args: &[Expr]) -> Result<Next, EvalError> {
        if let Err(value) = self.ensure_capability_allowed("Needs", Capability::FileRead) {
            return Ok(Next::Return(value));
        }
        let Ok(config) = self.compile_needs_call_from_resolved_args(args) else {
            return self.eval_needs(args).map(Next::Return);
        };
        if self.loaded_packages.contains(&config.context) {
            return Ok(Next::Return(system_expr("Null")));
        }
        if !self.has_file_io() {
            self.emit_no_file_io_message();
            return Ok(Next::Return(system_expr("$Failed")));
        }
        Ok(Next::Load(
            Request::Get(config.load_spec.clone()),
            Box::new(Loader::Needs(config)),
        ))
    }

    pub(in crate::runtime) fn vm_get(&mut self, args: &[Expr]) -> Result<Next, EvalError> {
        if let Err(value) = self.ensure_capability_allowed("Get", Capability::FileRead) {
            return Ok(Next::Return(value));
        }
        let Ok(spec) = self.compile_load_target_from_resolved_args(args) else {
            return self.eval_get(args).map(Next::Return);
        };
        if !self.has_file_io() {
            self.emit_no_file_io_message();
            return Ok(Next::Return(system_expr("$Failed")));
        }
        match self.resolve_load_target(&spec) {
            Ok(path) => FileCursor::open(self, path),
            Err(error) => {
                self.emit_loader_message("Get", &error);
                Ok(Next::Return(system_expr("$Failed")))
            }
        }
    }

    pub(in crate::runtime) fn vm_loads_stub(&self, name: &Symbol) -> bool {
        self.declared_stubs.contains(name)
            && !self.loaded_packages.iter().any(|p| p == name.context())
    }

    pub(in crate::runtime) fn vm_autoload(name: Symbol) -> Next {
        Next::Load(
            Request::Needs(name.context().to_owned()),
            Box::new(Loader::Stub(name)),
        )
    }
}
