use crate::{Msg, model::Draft, starts::StartChoices, views::Action};

/// What a draft starts with of one kind, and what it may start with
/// instead.
#[derive(Debug, Clone)]
pub struct Chooser {
    pub chosen: String,
    /// Every option in the daemon's order, the chosen one among them.
    pub options: Vec<Action>,
}

impl Chooser {
    /// The option after the chosen one, the first after the last, where
    /// there is another to choose.
    pub fn next(&self) -> Option<&Action> {
        self.other(1)
    }

    /// The option before the chosen one, the last before the first, where
    /// there is another to choose.
    pub fn previous(&self) -> Option<&Action> {
        self.other(self.options.len().saturating_sub(1))
    }

    fn other(&self, ahead: usize) -> Option<&Action> {
        let chosen = (self.options.iter()).position(|option| option.label == self.chosen)?;
        let other = (chosen + ahead) % self.options.len();
        (other != chosen).then(|| &self.options[other])
    }
}

pub(crate) fn mode(choices: &StartChoices, draft: &Draft) -> Option<Chooser> {
    let chosen = choices.mode(draft.mode.as_ref())?.name.to_string();
    let options = (choices.modes.iter())
        .map(|mode| Action::new(mode.name.to_string(), Msg::ChooseMode(mode.name.clone())))
        .collect();
    Some(Chooser { chosen, options })
}

pub(crate) fn agent(choices: &StartChoices, draft: &Draft) -> Option<Chooser> {
    let chosen = choices.agent(draft.agent.as_ref())?.to_string();
    let options = (choices.agents().into_iter())
        .map(|agent| Action::new(agent.to_string(), Msg::ChooseAgent(agent.clone())))
        .collect();
    Some(Chooser { chosen, options })
}
