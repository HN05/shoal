//! The terminal hosts that run agents, chats and demos, and the places and
//! sessions they open. Generic code never names a terminal host. See
//! `docs/design/terminals.md`.
mod agent_sessions;
mod demo_places;
mod environment;
pub mod groups;
mod herdr;
mod here;
mod host;
pub mod hosts;
mod labelled;
pub mod managed_rex;
mod naming;
mod opening;
pub mod place_plan;
mod placement;
pub mod placing;
mod prompts;
pub mod queued;
mod recorded;
mod rerun;
pub mod resume_reports;
mod rex;
pub mod sessions;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod tmux;
mod typed;
mod zellij;
mod zmx;

pub(crate) use agent_sessions::OwnerKind;
pub use agent_sessions::{Owner, Session, chat_session_name};
pub use demo_places::{demo_screen, send_demo_keys};
pub use environment::{
    apply_start_environment, detached_start_environment, place_environment, place_variable_names,
    start_environment,
};
pub use here::{current_origin, current_place, origin_here, place_closed, with_instance};
#[cfg(any(test, feature = "test-support"))]
pub use host::Closes;
pub(crate) use host::Sessions;
pub use host::{
    Attaches, Dedicated, Demo, DemoWorker, Demos, Destination, Elsewhere, GroupSpace, HomeOpening,
    HomeShell, Host, Nested, OpenedShell, PlaceState, Places, Start, Watched, Watches,
};
pub(crate) use hosts::enabled_host;
pub use hosts::{
    Beside, Configured, Options, background_place, current, hosts, installed_hosts,
    keeps_agents_in_sessions, launcher_program, named, names_places,
};
pub use labelled::labelled_group;
pub use naming::PlaceName;
pub(crate) use opening::show_opened;
pub use opening::{
    chat_place_env, open_in_background, place_env, shoal_command, show_place_elsewhere,
};
pub use placement::Placement;
pub use prompts::{
    PromptSession, WAKE_HEADING, send_keys, submitted_by_shoal, typable, typed_prompts,
};
pub(crate) use recorded::shown_elsewhere;
pub use recorded::{
    Recorded, attach, known_sessions, left_open, open_session_owners, report_detach,
    session_owners, sessions, show_elsewhere, shown_here,
};
pub use rerun::{leave_shell_for_rerun, mark_place_for_rerun};
pub use rex::names::{SpaceNames, follow_session_names, relabel_space_session};
pub use rex::restored::restore_place;
pub use typed::run as run_launch;

use shoal_core::{
    agents, build, config, env, execution, fsutil, paths, placeholders, process, shell, tools,
    workers,
};
use shoal_protocol::{agent, model, state};
use shoal_subprocess as subprocess;

#[cfg(test)]
mod helper_tests {
    shoal_core::helper_tests!();
}
#[cfg(test)]
shoal_core::prepare_test_process!();
