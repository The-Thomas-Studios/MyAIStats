//! MyAIStats core: discovery, parsing, dedup, pricing, storage and aggregation.
//!
//! This crate has no Tauri dependency so it can be unit-tested in isolation.

pub mod accounts;
pub mod achievements;
pub mod agents;
pub mod alerts;
pub mod anomaly;
pub mod api;
pub mod card;
pub mod city;
pub mod claude_desktop;
pub mod cloud;
pub mod code;
pub mod compare;
pub mod context;
pub mod data;
pub mod db;
pub mod demo;
pub mod efficiency;
pub mod env;
pub mod forecast;
pub mod gifenc;
pub mod git;
pub mod i18n;
pub mod import;
pub mod incognito;
pub mod interop;
pub mod local;
pub mod mcp;
pub mod merge;
pub mod model;
pub mod net;
pub mod phone;
pub mod plans;
#[cfg(feature = "plugins")]
pub mod plugins;
pub mod portable;
pub mod pricing;
pub mod project;
pub mod query;
pub mod report;
pub mod resets;
pub mod savings;
pub mod scanner;
pub mod search;
pub mod settings;
pub mod sources;
pub mod sqlite_ro;
pub mod statusline;
pub mod survival;
pub mod tags;
pub mod timing;
pub mod tz;
pub mod update;
pub mod util;
pub mod wincred;
pub mod wrapped;

#[cfg(test)]
mod testutil;

pub const APP_NAME: &str = "MyAIStats";
