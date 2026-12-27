//! Splits each alert, which one recipient had, into the alert and that
//! recipient's receipt of it.
use anyhow::{Context as _, Result};
use serde_json::{Map, Value};
use shoal_store::Key;
use shoal_store::schema::Sources;

/// The fields an alert's record kept of its recipient.
const RECEIPT: [&str; 6] = [
    "recipient_id",
    "read",
    "wakes",
    "for_user",
    "in_chat",
    "attachments",
];

/// The receipt of each alert's recipient.
pub(super) fn receipts(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let alerts = with_recipients(sources)?.into_iter();
    let receipts = alerts.map(|(id, alert)| {
        let kept = (alert.into_iter()).filter(|(field, _)| RECEIPT.contains(&field.as_str()));
        let mut receipt: Map<String, Value> = kept.collect();
        let recipient = (receipt.get("recipient_id").and_then(Value::as_str))
            .context("an alert names no recipient")?;
        let key = Key::new(format!("{id}/{recipient}"));
        receipt.insert("alert_id".into(), id.into());
        Ok((key, receipt.into()))
    });
    receipts.collect()
}

/// Each alert without its recipient's fields.
pub(super) fn alerts_without_recipients(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let alerts = with_recipients(sources)?.into_iter();
    let without = alerts.map(|(id, mut alert)| {
        alert.retain(|field, _| !RECEIPT.contains(&field.as_str()));
        (Key::new(id.to_string()), alert.into())
    });
    Ok(without.collect())
}

/// The alerts whose records still keep their recipient, by number.
fn with_recipients(sources: &Sources<'_>) -> Result<Vec<(i64, Map<String, Value>)>> {
    let mut alerts = Vec::new();
    for alert in sources.records("alerts")? {
        let Value::Object(alert) = alert else {
            anyhow::bail!("an alert is no object");
        };
        if alert.contains_key("recipient_id") {
            let id = (alert.get("id").and_then(Value::as_i64)).context("an alert has no number")?;
            alerts.push((id, alert));
        }
    }
    Ok(alerts)
}
