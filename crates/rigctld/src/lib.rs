pub mod app;
pub mod config;
pub mod ipc;
pub mod logging;
pub mod paths;
pub mod persistence;
pub mod profile_name;
pub mod startup;

pub use app::{Application, run};
