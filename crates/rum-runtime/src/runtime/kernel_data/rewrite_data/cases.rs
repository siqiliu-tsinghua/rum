use super::*;

mod collect;
mod delete;
mod match_q;
mod pattern_resolution;

#[cfg(any(test, feature = "suspension-vm"))]
pub(in crate::runtime) use delete::{DeleteStep, VmDelete};
