//! `shoal internal refused-call`: the hook that records a refused shell call
//! combining a `shoal` command with others, and prints the note after the
//! batch it was in. The records stay in the agent's own temporary directory,
//! one file per call, so the hooks need no daemon.
use std::path::PathBuf;

use anyhow::Result;

use crate::{
    agents::{
        integration,
        refused_calls::{self, NOTE, RefusalEvent},
    },
    ai::IntegrationKind,
};

/// Act on the hook event on stdin of an agent with `integration`.
pub fn handle(integration: IntegrationKind) -> Result<i32> {
    let Some(event) = super::input::event() else {
        return Ok(0);
    };
    let records = Records(std::env::temp_dir().join(refused_calls::RECORDS));
    match self::integration(integration).refusal_event(&event) {
        Some(RefusalEvent::Refused { call, command })
            if refused_calls::combines_shoal(&command) =>
        {
            records.add(&call)?;
        }
        Some(RefusalEvent::Batch { calls }) if records.take(&calls) => {
            shoal_core::outln!("{}", super::output(&event.to_string(), NOTE));
        }
        Some(RefusalEvent::Refused { .. } | RefusalEvent::Batch { .. }) | None => {}
    }
    Ok(0)
}

/// How often a record is written again after the directory vanished
/// under it: each time, another hook removed it in the moment between.
const WRITE_ATTEMPTS: u32 = 100;

/// The refused calls that await their note, in a directory of their own.
struct Records(PathBuf);

impl Records {
    /// Record `call`, creating the directory again when another hook's
    /// [`Self::take`] removed it before the record was written.
    fn add(&self, call: &str) -> Result<()> {
        let Some(path) = self.path(call) else {
            return Ok(());
        };
        let mut attempts = 0;
        loop {
            std::fs::create_dir_all(&self.0)?;
            match std::fs::write(&path, "") {
                Err(error)
                    if error.kind() == std::io::ErrorKind::NotFound
                        && attempts < WRITE_ATTEMPTS =>
                {
                    attempts += 1;
                }
                written => return Ok(written?),
            }
        }
    }

    /// Remove the records of `calls`, and the directory once it is empty, so
    /// that the batch hook stops running Shoal; whether any was recorded.
    fn take(&self, calls: &[String]) -> bool {
        let paths = calls.iter().filter_map(|call| self.path(call));
        let removed = paths.filter(|path| std::fs::remove_file(path).is_ok());
        let recorded = removed.count() > 0;
        let _ = std::fs::remove_dir(&self.0);
        recorded
    }

    /// The record of `call`; `None` for an ID that is no plain file name.
    fn path(&self, call: &str) -> Option<PathBuf> {
        let plain = !call.is_empty()
            && (call.chars()).all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        plain.then(|| self.0.join(call))
    }
}

#[cfg(test)]
mod tests;
