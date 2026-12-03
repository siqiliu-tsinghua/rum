pub mod catalog;
pub mod coverage;
pub mod descriptors;
pub mod fixtures;
pub mod manifest;
mod mutations;
pub mod support;

#[cfg(feature = "suspension-vm")]
mod feedback_vm;

#[cfg(feature = "suspension-vm")]
mod prepared_vm;
#[cfg(feature = "suspension-vm")]
mod vm_family;

#[cfg(feature = "suspension-vm")]
mod scope_vm;

#[cfg(feature = "suspension-vm")]
mod cursor_vm;

#[cfg(feature = "suspension-vm")]
mod iteration_vm;

#[cfg(feature = "suspension-vm")]
mod package_vm;
