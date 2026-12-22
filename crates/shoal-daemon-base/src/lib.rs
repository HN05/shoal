//! The daemon code that more than one of its subsystems uses.
// The interfaces declared here name `Absent` by the path `#[interface]` gives
// it in every other crate.
extern crate self as shoal_daemon_base;

use shoal_core::config;
use shoal_forge_types as forge;
use shoal_git as git;
use shoal_protocol::{model, protocol, state, time};
use shoal_store as store;

pub use migrations::SCHEMA;

pub mod alerts;
pub mod allocation;
pub mod approval_requests;
pub mod attestations;
pub mod blockers;
pub mod callers;
pub mod claims;
pub mod config_state;
pub mod containers;
pub mod events;
pub mod failures;
pub mod file_access;
pub mod file_copies;
pub mod foreign_follow_ups;
pub mod forge_access;
pub mod frames;
pub mod gates;
pub mod host_power;
pub mod jobs;
pub mod log;
pub mod merges;
mod migrations;
pub mod notifications;
pub mod open_items;
pub mod operations;
pub mod ownership;
pub mod permitted_actions;
pub mod readers;
pub mod retention;
pub mod root_moves;
pub mod run_usage;
pub mod seed_starts;
pub mod shared_limits;
pub mod shared_polls;
pub mod signals;
pub mod slow_record;
pub mod stops;
pub mod workspace_heads;
pub mod writable;

/// What a test stands in with for an interface it does not supply. The
/// `#[interface]` attribute of `shoal-interface-derive` implements each
/// interface for it, its every method panicking.
pub struct Absent;

#[cfg(test)]
shoal_core::prepare_test_process!();

#[cfg(test)]
mod specs;
