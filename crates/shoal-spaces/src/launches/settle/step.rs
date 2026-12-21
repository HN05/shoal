use shoal_protocol::launches::settling::{Dialogue, OpenChoice};

#[derive(Debug)]
pub(super) enum Step<T> {
    Settled(T),
    Open(OpenChoice),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Asks {
    pub picks: bool,
    pub prompts: bool,
    /// Only the user's own terminal registers a repository the launch names
    /// that none is, for a start below no space in a repository, which would
    /// take that space's.
    pub registers: bool,
}

impl Asks {
    pub(super) fn of(dialogue: &Dialogue, registers: bool, below_repository: bool) -> Self {
        let prompts = dialogue.answers.prompts();
        Self {
            picks: dialogue.answers.picks(),
            prompts,
            registers: prompts && registers && !below_repository,
        }
    }
}
