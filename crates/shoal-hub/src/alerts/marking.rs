use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    alerts::AlertMarks,
    link::{Call, Reply},
};

use super::copies;
use crate::{Hub, daemon::Daemon, log};

impl Hub {
    pub async fn mark_alerts(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        marks: AlertMarks,
    ) -> Result<()> {
        if self.is_hub(daemon) {
            return self.take_alert_marks(machine, marks).await;
        }
        let machine = machine.clone();
        self.call_or_hold(Call::MarkAlerts { machine, marks })
            .await
            .map(drop)
    }

    pub(crate) async fn take_alert_marks(
        &self,
        machine: &MemberId,
        marks: AlertMarks,
    ) -> Result<()> {
        let (member, taken) = (machine.clone(), marks.clone());
        let changed = (self.store)
            .write(move |tx| copies::mark(tx, &member, &taken))
            .await?;
        if let Some(changed) = changed {
            self.alert_changes.send(changed);
        }
        if machine == &self.own_member().await? {
            return self.notifications.take_marks(marks).await;
        }
        if let Some(calls) = self.links.calls(machine) {
            tokio::spawn(async move {
                match calls.call(Call::AlertsMarked { marks }).await {
                    Ok(Reply::Delivered) => {}
                    Ok(reply) => log!("hub: a machine answered marks with an unexpected {reply:?}"),
                    Err(error) => log!("hub: could not pass marks of alerts on: {error:#}"),
                }
            });
        }
        Ok(())
    }
}
