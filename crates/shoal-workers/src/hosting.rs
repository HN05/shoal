//! Where Shoal runs work for the caller's terminal: in it, or in the
//! background through a [`Host`](crate::terminal::Host).
mod add_place;
mod demos;
mod here;
mod launch;
mod naming;
mod session;
mod shell;

pub use crate::terminal::demo_screen;
pub use add_place::{Place, follows_caller, host_space, open_shell};
pub use demos::{open_demo, send_demo_keys, show_for_viewer, start_demo};
pub use here::{
    close_background_place_when_done, close_here_when_done, closes_with, label_current,
    record_owned_here,
};
pub use launch::{AgentSpace, opens_beside, run_agent, start_place};
pub use naming::{Labels, Renamed, relabel_space};
pub use session::{Session, run_session};
pub use shell::enter_directory;

use crate::caller::Caller;
