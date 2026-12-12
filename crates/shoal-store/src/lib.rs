//! The daemon's SQLite store, its schema and migrations, the records it
//! holds in memory, and the record functions every subsystem shares.
pub mod agent_handoffs;
pub mod agent_queue;
pub mod agent_states;
pub mod among;
pub mod applied_reports;
mod batches;
mod boundary;
pub mod claims;
pub mod end_causes;
pub mod executions;
mod guards;
pub mod jobs;
pub mod journal;
pub mod kind_ids;
pub mod kinds;
pub mod lifecycle;
pub mod log;
mod migrations;
pub mod narrowings;
pub mod number_holds;
pub mod operation_kinds;
pub mod operations;
pub mod origins;
pub mod parent_records;
#[cfg(test)]
mod ports;
mod read;
pub mod records;
pub mod removed_spaces;
pub mod repositories;
mod rows;
pub mod schema;
mod snapshots;
pub mod space_files;
pub mod space_records;
pub mod spaces;
mod sql;
pub mod state;
mod store;
#[cfg(test)]
mod test_kinds;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod thread_numbers;
pub mod transitions;
pub mod tree;
pub mod turn_retries;
pub mod workspace_records;
mod write;

pub use batches::{Batch, affected};
pub use executions::{
    AgentExecution, ExecutionWriter, RecordedExecution, RecordedExecutionKind, StoredExecution,
    agent_executions, agent_wrappers, all_executions, execution_spaces, executions,
    executions_among, find_execution,
};
pub use guards::{
    ensure_no_pending_move, ensure_path_unrecorded, ensure_repository_not_moving, not_ready,
    repository_moving, repository_removing, require_ready, require_ready_space,
};
pub use kinds::Key;
pub use migrations::CORE;
pub use read::Read;
pub use repositories::{free_repository_number, repositories, repository};
pub use rows::MadeForRecord;
pub use schema::{Schema, Schemas, state_version};
pub use sql::{exists, json_column};
pub use state::State;
pub use store::Store;
pub use write::{CommitFlag, Write};

#[doc(hidden)]
pub mod __private {
    pub use anyhow;
    pub use shoal_protocol::subscriptions::changes::Affected;
}
