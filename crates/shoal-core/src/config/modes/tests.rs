use super::{ModeName, defining};
use crate::model::ModeSpace;

#[test]
fn a_setup_takes_the_definition_of_its_base_mode() {
    let chat = ModeSpace {
        worktree: false,
        repository: false,
    };
    let setup = |space| defining(&ModeName::SETUP, space).unwrap();
    assert_eq!(setup(ModeSpace::WORKSPACE), ModeName::DEFAULT);
    assert_eq!(setup(chat), ModeName::ORCHESTRATE);
    assert_eq!(defining(&ModeName::PLAN, chat).unwrap(), ModeName::PLAN);
}
