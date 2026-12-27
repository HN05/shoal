//! Length-prefixed MessagePack over the daemon's Unix socket. Bump
//! [`VERSION`] whenever a request, response, or event changes shape or
//! spelling.
// Every arm names its variants, so each classifier decides a new request
// method or policy variant.
#![deny(clippy::wildcard_enum_match_arm)]
mod agents;
mod alerts;
mod approvals;
mod apps;
mod assignments;
mod branches;
mod chats;
mod ci;
mod config;
mod containers;
mod conversions;
mod daemon;
mod demos;
mod devices;
mod diffs;
mod edits;
mod executions;
mod files;
mod forwarding;
mod frames;
mod hub;
mod items;
mod launches;
mod machines;
mod merging;
pub mod operations;
mod overviews;
mod permissions;
mod places;
mod ports;
mod queue;
mod reads;
mod recovery;
mod removal;
mod repetition;
mod repositories;
mod request;
mod resources;
mod response;
mod reviews;
mod secrets;
mod simulators;
mod spaces;
mod status;
mod subscriptions;
mod threads;
pub mod timing;
mod triggers;
mod version;
mod watches;
mod workspaces;
mod wrapper;

pub use agents::{
    AgentMethod, ExpectedTurn, SubagentChange, TurnEnd, WaitingUpdates, WakeEnd, WokenTurn,
};
pub use alerts::{AlertMethod, AlertTarget, AlertsFor};
pub use approvals::ApprovalMethod;
pub use apps::AppMethod;
pub use assignments::{AssignmentMethod, SavedAgent};
pub use branches::BranchMethod;
pub use chats::{ChatMethod, ChatRoot};
pub use ci::{ApprovedRuns, CiMethod, RunsOf};
pub use config::{ConfigMethod, ConfigTarget, RepositoryLayers};
pub use containers::ContainerMethod;
pub use conversions::{AgentChange, AgentSwitch, ConversionMethod};
pub use daemon::{DaemonMethod, Exit, ExitRequest, ExitWhen, Exited, Work, WorkPlace};
pub use demos::DemoMethod;
pub use devices::DeviceMethod;
pub use diffs::DiffMethod;
pub use edits::{EditFilter, EditMethod};
pub use executions::{ExecutionMethod, SessionSignal};
pub use files::FileMethod;
pub use forwarding::{Forwarding, Target, attaches_files};
pub use frames::{
    Encoding, FrameBuffer, FrameTooLarge, MAX_FRAME, Responses, byte_pieces, decode, frame,
    frame_pages, read, read_opening, read_response, text_pieces, write,
};
pub use hub::{HubMethod, JoinVia};
pub use items::{DownloadPiece, ItemContext, ItemMethod, RepoTarget, ViewPiece};
pub use launches::{DetachedRun, LaunchAnswer, LaunchMethod, Launched, PooledLaunch, Started};
pub use machines::MachineMethod;
pub use merging::MergingMethod;
pub use operations::OperationMethod;
pub use overviews::OverviewMethod;
pub use permissions::PermissionMethod;
pub use places::PlaceMethod;
pub use ports::PortMethod;
pub use queue::{BlockerDone, QueueMethod, RetryStart};
pub use recovery::{RecoveryMethod, SavedPiece};
pub use removal::{Above, HeldPackageOf, QueuedLaunches, RemovalMethod, UntrackedProcesses};
pub use repositories::RepositoryMethod;
pub use request::{Envelope, Lifetime, Method, Operation, Reattachment, Request, name_of};
pub use resources::ResourceMethod;
pub use response::{Body, ErrorCode, RemoteError, Response};
pub use reviews::{ReviewMethod, ReviewPiece};
pub use secrets::SecretMethod;
pub use simulators::SimulatorMethod;
pub use spaces::{SpaceChange, SpaceMethod};
pub use status::{
    AccessStall, DaemonStatus, MemoryLimitSource, PRIVACY_PROMPT, SliceMemoryCap, WorkMemoryLimit,
};
pub use subscriptions::SubscriptionMethod;
pub use threads::ThreadMethod;
pub use triggers::TriggerMethod;
pub use version::VERSION;
pub use watches::WatchMethod;
pub use workspaces::{
    CommitStart, CopyOrigin, CopySource, CreationOptions, NewBranch, PullHead, WorkspaceMethod,
    WorktreeStart,
};
pub use wrapper::{
    Control, ExecutionEvent, RESTORE_WAITS, RESUME_NARROWING, Reattach, ScopeMemory,
};

#[cfg(test)]
mod tests;
