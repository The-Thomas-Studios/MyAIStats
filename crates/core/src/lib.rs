//! MyAIStats core: discovery, parsing, dedup, pricing, storage and aggregation.
//!
//! This crate has no Tauri dependency so it can be unit-tested in isolation.

pub mod api;
pub mod db;
pub mod demo;
pub mod env;
pub mod import;
pub mod merge;
pub mod model;
pub mod net;
pub mod pricing;
pub mod project;
pub mod query;
pub mod scanner;
pub mod settings;
pub mod sources;
pub mod sqlite_ro;
pub mod tz;
pub mod util;

pub const APP_NAME: &str = "MyAIStats";
