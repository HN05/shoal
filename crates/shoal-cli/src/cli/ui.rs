//! Every prompt requires a terminal and is canceled with Ctrl-C or Esc.
//! Non-interactive callers pass explicit arguments and flags such as `--yes`
//! instead, and are refused naming what the prompt asks for, or the option a
//! caller names with [`require_argument`] or [`require_one_of`].
mod acting;
mod answers;
mod current;
mod elsewhere;
mod fzf;
mod item_spaces;
mod keys;
mod labels;
mod lines;
mod linked;
mod machines;
mod modes;
mod offers;
mod picker;
mod prompt;
mod rows;
mod several;
mod skill_sources;
mod sources;
mod space_sets;
mod spaces;
mod views;
mod workspaces;
mod worktrees;

pub use acting::Acting;
pub use answers::{Answering, pick_answer};
pub use current::{
    current_item, current_repository, current_selector, current_space, current_space_text,
    in_current_repository, launch_named, named_current, named_currents, named_item, named_items,
    named_repository, named_space, named_start_target, own_repository,
};
use elsewhere::elsewhere_entries;
pub use item_spaces::{
    LookedUp, given_space, given_spaces, given_spaces_among, given_spaces_here,
    given_spaces_listed, look_up_each, look_up_each_here, maybe_space_of, space_of, space_targets,
    space_targets_among, warn_left_out,
};
pub use keys::Key;
pub use labels::{label_changes, label_suggestions};
pub use lines::typed_lines;
pub use linked::pick_linked;
pub use machines::{can_pick_machine, pick_machine};
pub use modes::pick_mode;
pub use picker::*;
pub use prompt::*;
pub use rows::*;
pub use several::{Report, confirm_losses, failure, losses_text, pick_many, pick_many_selected};
pub use skill_sources::pick_skill_source;
pub use sources::{pick_branch, pick_source};
pub use space_sets::{SetSpaces, confirmed_members_but, listing};
pub use spaces::*;
pub use views::*;
pub use workspaces::*;
pub use worktrees::*;
