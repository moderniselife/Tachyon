#![allow(clippy::type_complexity, clippy::large_enum_variant)]
//! Tachyon's built-in TV channels (replacing Tunarr + Syndicate).
pub mod catalog;
pub mod classify;
pub mod model;
pub mod planner;
#[cfg(test)]
mod planner_tests;
pub mod service;
pub mod store;
#[doc(hidden)]
pub mod testkit;

pub use service::{
    guide, programme_at, replan, run_daily, run_once, upcoming, Airing, GuideEntry, RunOptions,
    RunReport,
};
pub use store::{Channel, ChannelError, ChannelPatch, NewChannel};
pub mod ai;
pub mod aiops;
pub mod import_syndicate;
pub mod import_tunarr;
