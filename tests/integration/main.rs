//! The root package's integration tests, one module per area, in one binary
//! so that a build links them once.
mod acquisition;
mod add;
mod completions;
mod config;
mod daemon;
mod fixtures;
mod forge;
mod hub;
mod output;
mod overviews;
mod runner;
mod shell;
mod skills;
mod support;
mod workspaces;
