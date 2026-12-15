//! The task system (workbench/contrib/tasks): problem matchers and the collectors that turn task output into markers.

pub mod configuration;
pub mod definitions;
#[cfg(not(target_family = "wasm"))]
pub mod problem_collector;
#[cfg(not(target_family = "wasm"))]
pub mod problem_matcher;
pub mod templates;
