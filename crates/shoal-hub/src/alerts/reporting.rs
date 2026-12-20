use anyhow::{Result, anyhow};
use shoal_daemon_base::alerts::reporting;
use shoal_protocol::hub::{
    alerts::{AlertsReport, UsersAlerts},
    link::{Call, Reply},
};
use shoal_store::{
    Key, State, Store,
    space_files::ChangedPaths,
    space_records::ChangedNumbers,
    watches::{Changes, Interest, Route, Watch},
};
use tokio::time::Instant;

use crate::{
    Hub,
    daemon::Daemon,
    log,
    members::{self, record::HubMemberKind},
    membership,
    reports::{QUIET, RETRY, SETTLE, Sink},
    session::Calls,
};

mod snapshot;
use snapshot::Snapshot;

struct MemberName;

impl Route for MemberName {
    type Source = HubMemberKind;
    type Target = HubMemberKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let old = before
            .get::<HubMemberKind>(key)
            .map(|member| &member.stored.name);
        let new = after
            .get::<HubMemberKind>(key)
            .map(|member| &member.stored.name);
        (old != new).then(|| key.clone()).into_iter().collect()
    }
}

impl Sink<'_> {
    /// What records the name of the machine that reports.
    pub(crate) fn machine_name_interest(&self) -> Interest {
        match self {
            Self::Hub(own) => Interest::one::<MemberName>(Key::new(own.as_str())),
            Self::Link(_) => Interest::all::<membership::MembershipKind>(),
        }
    }

    fn watch_alerts(&self, store: &Store) -> Watch {
        let related = [
            self.machine_name_interest(),
            Interest::all::<ChangedNumbers>(),
            Interest::all::<ChangedPaths>(),
        ];
        store.watch_records(reporting::interests().into_iter().chain(related))
    }

    fn file_owner(&self, state: &State) -> String {
        match self {
            Self::Hub(own) => members::name(state, own),
            Self::Link(_) => membership::load(state).map(|joined| joined.membership.name),
        }
        .unwrap_or_else(crate::process::machine::hostname)
    }
}

impl Hub {
    pub(crate) async fn report_alerts(&self, daemon: &dyn Daemon, sink: &Sink<'_>) -> Result<()> {
        let mut stored = sink.watch_alerts(&self.store);
        let first = self.first_alert_report(daemon, sink);
        let mut snapshot = self.slow_record.pass("hub alert report", first).await?;
        let mut reported = Instant::now();
        loop {
            let changes = snapshot
                .next(&self.store, &mut stored, reported + QUIET)
                .await;
            let reporting = async {
                let state = self.store.state();
                let users = snapshot.delta(
                    &state,
                    sink.file_owner(&state),
                    changes,
                    reported.elapsed() >= QUIET,
                );
                if let Some(users) = users {
                    self.report_alerts_once(daemon, sink, &mut snapshot, users)
                        .await?;
                    reported = Instant::now();
                }
                anyhow::Ok(())
            };
            self.slow_record.pass("hub alert report", reporting).await?;
        }
    }

    async fn first_alert_report(&self, daemon: &dyn Daemon, sink: &Sink<'_>) -> Result<Snapshot> {
        let mut snapshot = {
            let state = self.store.state();
            Snapshot::read(&state, sink.file_owner(&state))
        };
        let users = snapshot.whole();
        self.report_alerts_once(daemon, sink, &mut snapshot, users)
            .await?;
        Ok(snapshot)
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

    async fn report_alerts_once(
        &self,
        daemon: &dyn Daemon,
        sink: &Sink<'_>,
        snapshot: &mut Snapshot,
        users: UsersAlerts,
    ) -> Result<()> {
        let numbers = snapshot.numbers();
        let report = AlertsReport {
            users: Some(users),
            ..numbers.clone()
        };
        let answer = match sink {
            Sink::Hub(own) => self.record_alert_report(own, report).await?,
            Sink::Link(calls) => match calls.call(Call::ReportAlerts { report }).await? {
                Reply::AlertsReported(numbering) => numbering,
                reply => return Err(anyhow!("the hub answered with an unexpected {reply:?}")),
            },
        };
        snapshot.acknowledge(&answer);
        self.take_alert_numbering(daemon, numbers, answer).await
    }
}

impl Snapshot {
    async fn next(&self, store: &Store, stored: &mut Watch, quiet: Instant) -> Changes {
        let first = loop {
            tokio::select! {
                changes = stored.changed() => {
                    if !self.acknowledged(&store.state(), &changes) {
                        break changes;
                    }
                }
                () = tokio::time::sleep_until(quiet) => break Changes::Keys(Default::default()),
            }
        };
        settled(stored, first).await
    }
}

async fn settled(stored: &mut Watch, first: Changes) -> Changes {
    tokio::time::sleep(SETTLE).await;
    match (first, stored.drain()) {
        (changes, None) => changes,
        (Changes::Keys(mut keys), Some(Changes::Keys(more))) => {
            keys.extend(more);
            Changes::Keys(keys)
        }
        _ => Changes::Rebuild,
    }
}

#[cfg(test)]
mod tests;
