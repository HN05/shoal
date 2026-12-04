//! What a step of a settling round settles or leaves open, and what the
//! round's caller can answer.
use shoal_protocol::launches::settling::{Dialogue, OpenChoice};

/// What a step decides when it refuses nothing.
#[derive(Debug)]
pub(super) enum Step<T> {
    Settled(T),
    Open(OpenChoice),
}

/// What the caller of a round can answer.
#[derive(Debug, Clone, Copy)]
pub(super) struct Asks {
    /// It picks among options.
    pub picks: bool,
    /// It answers yes or no, or types text.
    pub prompts: bool,
    /// It registers a repository the launch names that none is, as only
    /// the user's own terminal does, for a start below no space in a
    /// repository, which would take that space's.
    pub registers: bool,
}

impl Asks {
    /// A caller `registers` repositories where its terminal may, as the
    /// user's does.
    pub(super) fn of(dialogue: &Dialogue, registers: bool, below_repository: bool) -> Self {
        let prompts = dialogue.answers.prompts();
        Self {
            picks: dialogue.answers.picks(),
            prompts,
            registers: prompts && registers && !below_repository,
        }
    }
}
