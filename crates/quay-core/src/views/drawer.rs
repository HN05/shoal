//! The terminal drawer: the selected space's agent terminal and its
//! terminal demos, which the shell draws with Ghostty.
use super::{Action, panel::terminal_demos};
use crate::{Model, Msg, effects::TerminalTarget};

#[derive(Debug, Clone)]
pub struct Drawer {
    pub tabs: Vec<TerminalTab>,
    pub close: Action,
}

#[derive(Debug, Clone)]
pub struct TerminalTab {
    pub title: String,
    pub target: TerminalTarget,
    pub active: bool,
    pub open: Action,
}

pub(crate) fn drawer(model: &Model) -> Option<Drawer> {
    if !model.ui.drawer.open {
        return None;
    }
    let space = model.ui.selected_space()?;
    let agent = (
        "Agent".to_owned(),
        TerminalTarget::Agent {
            space: space.clone(),
        },
    );
    let demos = terminal_demos(model, space).into_iter().map(|demo| {
        let name = demo.launch.name.clone();
        let target = TerminalTarget::Demo {
            space: space.clone(),
            name: name.clone(),
        };
        (name, target)
    });
    let tabs = std::iter::once(agent)
        .chain(demos)
        .map(|(title, target)| TerminalTab {
            active: model.ui.drawer.active.as_ref() == Some(&target),
            open: Action::new(title.clone(), Msg::OpenTerminal(target.clone())),
            title,
            target,
        })
        .collect();
    Some(Drawer {
        tabs,
        close: Action::new("Close", Msg::ToggleDrawer),
    })
}
