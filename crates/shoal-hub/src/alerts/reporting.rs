use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use shoal_daemon_base::notifications;
use shoal_protocol::{
    alerts::Alert,
    hub::{
        alerts::{AlertsReport, UsersAlerts},
        link::{Call, Reply},
    },
};
use tokio::time::Instant;

use super::numbering;
use crate::{
    Hub,
    daemon::Daemon,
    log,
    reports::{QUIET, RETRY, SETTLE, Sink},
    session::Calls,
};

#[derive(Default, PartialEq)]
struct Reported {
    numbers: AlertsReport,
    users: BTreeMap<i64, Alert>,
}

impl Hub {
    pub(crate) async fn report_alerts(&self, daemon: &dyn Daemon, sink: &Sink<'_>) -> Result<()> {
        // Watch before reading, so a change in between still reports.
        let mut stored = self.store.watch_changes();
        let first = async {
            let current = self.reported_alerts(daemon).await?;
            let users = UsersAlerts::Whole(current.users.values().cloned().collect());
            self.report_alerts_once(daemon, sink, current, users).await
        };
        let mut sent = self.slow_record.pass("hub alert report", first).await?;
        let mut reported = Instant::now();
        loop {
            tokio::select! {
                changed = stored.changed() => changed?,
                () = tokio::time::sleep_until(reported + QUIET) => {}
            }
            tokio::time::sleep(SETTLE).await;
            stored.borrow_and_update();
            let reporting = async {
                let current = self.reported_alerts(daemon).await?;
                if current != sent || reported.elapsed() >= QUIET {
                    let users = changes(&sent.users, &current.users);
                    sent = (self.report_alerts_once(daemon, sink, current, users)).await?;
                    reported = Instant::now();
                }
                anyhow::Ok(())
            };
            self.slow_record.pass("hub alert report", reporting).await?;
        }
    }

    pub(crate) async fn keep_reporting_alerts(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
    ) -> std::convert::Infallible {
        loop {
            if let Err(error) = self.report_alerts(daemon, &Sink::Link(calls)).await {
                log!("hub: could not report this machine's alerts: {error:#}");
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    async fn reported_alerts(&self, daemon: &dyn Daemon) -> Result<Reported> {
        let machine = self.machine_name(daemon).await;
        let (numbers, kept) = (self.store)
            .read(|db| Ok((numbering::reported(db.state()), notifications::kept(db)?)))
            .await?;
        let users = (kept.into_iter())
            .map(|mut alert| {
                alert.files_kept_on(&machine);
                (alert.id, alert)
            })
            .collect();
        Ok(Reported { numbers, users })
    }

    async fn report_alerts_once(
        &self,
        daemon: &dyn Daemon,
        sink: &Sink<'_>,
        current: Reported,
        users: UsersAlerts,
    ) -> Result<Reported> {
        let report = AlertsReport {
            users: Some(users),
            ..current.numbers.clone()
        };
        let answer = match sink {
            Sink::Hub(own) => self.record_alert_report(own, report).await?,
            Sink::Link(calls) => match calls.call(Call::ReportAlerts { report }).await? {
                Reply::AlertsReported(numbering) => numbering,
                reply => return Err(anyhow!("the hub answered with an unexpected {reply:?}")),
            },
        };
        let numbers = current.numbers.clone();
        self.take_alert_numbering(daemon, numbers, answer).await?;
        let numbers = numbering::reported(&self.store.state());
        Ok(Reported {
            numbers,
            users: current.users,
        })
    }
}

fn changes(before: &BTreeMap<i64, Alert>, after: &BTreeMap<i64, Alert>) -> UsersAlerts {
    let changed = (after.iter())
        .filter(|(id, alert)| before.get(*id) != Some(*alert))
        .map(|(_, alert)| alert.clone())
        .collect();
    let removed = (before.keys())
        .filter(|id| !after.contains_key(*id))
        .copied()
        .collect();
    UsersAlerts::Changes { changed, removed }
}
