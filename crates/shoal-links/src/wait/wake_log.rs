use anyhow::Result;

use shoal_daemon_base::log;
use shoal_protocol::{
    events::SpaceEvent, links::Updates, protocol::WakeEnd, space_names::SpaceSelector,
};

use crate::{Links, daemon::Daemon};

impl Links {
    pub async fn report_wake_end(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        ended: &WakeEnd,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        let name = &space.name;
        match ended {
            WakeEnd::Failed { error } => {
                let error = error.clone();
                self.store
                    .write(move |db| {
                        shoal_store::journal::append_caused(
                            db,
                            &space.id,
                            SpaceEvent::WakeFailed,
                            None,
                            Some(&error),
                        )
                    })
                    .await?;
            }
            WakeEnd::AgentExited => log!("wake hook of {name} ended: its agent exited"),
            WakeEnd::AgentUnknown => {
                log!("wake hook of {name} ended: its agent's process could not be inspected");
            }
            WakeEnd::Stopped => {
                log!("wake hook of {name} ended: a stop of its agent came before the turn");
            }
            WakeEnd::Signalled { signal } => log!("wake hook of {name} ended by {signal}"),
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Ending {
    Superseded,
    Failed(String),
    Unanswered,
}

pub struct WakeWaitLog {
    name: String,
    answered: bool,
}

impl WakeWaitLog {
    pub fn start(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            answered: false,
        }
    }

    pub fn answered(mut self, answer: &Result<Updates>) {
        self.answered = true;
        if let Some(ending) = ending(answer) {
            self.log(&ending);
        }
    }

    fn log(&self, ending: &Ending) {
        let name = &self.name;
        match ending {
            Ending::Superseded => {
                log!("wake wait of {name} ended: a newer delivery or watch took its updates");
            }
            Ending::Failed(error) => log!("wake wait of {name} failed: {error}"),
            Ending::Unanswered => {
                log!(
                    "wake wait of {name} ended unanswered: its hook hung up or the daemon stopped"
                );
            }
        }
    }
}

impl Drop for WakeWaitLog {
    fn drop(&mut self) {
        if !self.answered {
            self.log(&Ending::Unanswered);
        }
    }
}

fn ending(answer: &Result<Updates>) -> Option<Ending> {
    match answer {
        Err(error) => Some(Ending::Failed(format!("{error:#}"))),
        Ok(updates) => updates.superseded.then_some(Ending::Superseded),
    }
}

#[cfg(test)]
mod tests;
