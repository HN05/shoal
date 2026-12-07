//! The daemon's SQLite store, its schema and migrations, the records it
//! holds in memory, and the record functions every subsystem shares.
pub mod agent_handoffs;
pub mod among;
pub mod applied_reports;
mod boundary;
pub mod end_causes;
mod executions;
mod guards;
pub mod jobs;
pub mod journal;
pub mod kind_ids;
pub mod kinds;
pub mod lifecycle;
pub mod log;
mod migrations;
pub mod narrowings;
pub mod operation_kinds;
pub mod operations;
pub mod origins;
pub mod parent_records;
mod ports;
mod read;
pub mod records;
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
pub mod transitions;
pub mod tree;
pub mod workspace_records;
mod write;

pub use executions::{
    AgentExecution, EXECUTION_COLUMNS, ExecutionRecord, StoredExecution, agent_executions,
    agent_wrappers, all_executions, execution, execution_spaces, executions, executions_among,
    find_execution, record as execution_record,
};
pub use guards::{
    ensure_no_pending_move, ensure_no_pending_rename, ensure_path_unrecorded,
    ensure_repository_not_moving, ensure_space_not_moving, not_ready, repository_moving,
    repository_removing, require_ready, require_ready_space, space_moving,
};
pub use kinds::Key;
pub use migrations::CORE;
pub use narrowings::{narrowing, narrowing_column};
pub use ports::{PortRecord, port_record, ports};
pub use read::Read;
pub use rows::{
    MadeForRecord, REPOSITORY_COLUMNS, RepositoryRecord, WORKSPACE_COLUMNS, free_repository_number,
    made_for_column, repositories, repository, repository_record, workspace,
};
pub use schema::{Schema, Schemas, state_version};
pub use sql::{exists, json_column};
pub use state::State;
pub use store::Store;
pub use write::{CommitFlag, Write};

#[doc(hidden)]
pub mod __private {
    pub use anyhow;
}
