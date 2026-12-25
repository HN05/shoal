use std::{sync::Arc, time::Duration};

use crate::{Agents, daemon::Daemon, log, queue::LongRun};
use shoal_daemon_base::alerts::AlertKind;

const SWEEP_INTERVAL: Duration = Duration::from_secs(30);

pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn Daemon>) {
    loop {
        tokio::time::sleep(SWEEP_INTERVAL).await;
        let _operation = agents.gates.operation().await;
        agents.alert_long_runs(&*daemon).await;
    }
}

impl Agents {
    pub async fn alert_long_runs(&self, daemon: &dyn Daemon) {
        let long_runs = self.agent_queue.take_long_runs(std::time::Instant::now());
        for long_run in long_runs {
            let (space, message) = (&long_run.space, long_run_message(&long_run));
            let kind = AlertKind::CommandRunsLong;
            if let Err(error) = self.queue_agent_message(daemon, space, kind, message).await {
                log!("long run alert of space {space}: {error:#}");
                self.agent_queue.give_back_long_run(&long_run.id);
            }
        }
    }
}

fn long_run_message(long_run: &LongRun) -> String {
    let ran = shoal_daemon_base::log::elapsed(long_run.active);
    let expected = shoal_daemon_base::log::elapsed(long_run.expected);
    format!(
        "Your `shoal run` command `{}`, queue entry {}, has run for {ran}, against an expected {expected}. Shoal leaves it running. To stop it, end the `shoal run` process that follows it.",
        long_run.command, long_run.id
    )
}
