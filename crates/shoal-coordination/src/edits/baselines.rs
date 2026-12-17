use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    pub(crate) BaseKind(StoredBase) kind space_change_bases {
        const REFERENCES: &'static [Reference<StoredBase>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |base| Some(Key::new(base.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(base: &StoredBase) -> Key {
            Key::new(base.space_id.as_str())
        }

        fn space(base: &StoredBase) -> Option<SpaceId> {
            Some(base.space_id.clone())
        }

        fn affects(_state: &State, _base: &StoredBase) -> Vec<Affected> {
            Vec::new()
        }
    }
    schema = crate::SCHEMA;
    writer = BaseWriter;
    samples = vec![StoredBase {
        space_id: "work".into(),
        tree: "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into(),
    }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredBase {
    space_id: SpaceId,
    tree: String,
}

shoal_store::stored_record! {
    pub(crate) CommandKind(StoredCommand) kind space_change_commands {
        const REFERENCES: &'static [Reference<StoredCommand>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |command| Some(Key::new(command.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredCommand>] = &[COMMANDS_BY_SPACE];

        fn key(command: &StoredCommand) -> Key {
            Key::of(&[command.space_id.as_str(), &command.call])
        }

        fn space(command: &StoredCommand) -> Option<SpaceId> {
            Some(command.space_id.clone())
        }

        fn affects(_state: &State, _command: &StoredCommand) -> Vec<Affected> {
            Vec::new()
        }
    }
    schema = crate::SCHEMA;
    writer = CommandWriter;
    samples = vec![StoredCommand {
        space_id: "work".into(),
        call: "toolu_1".into(),
        started_at: UnixTime::from_seconds(1_795_721_037),
    }];
}

const COMMANDS_BY_SPACE: Index<StoredCommand> = Index {
    name: "by_space",
    key: |command| Some(Key::new(command.space_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCommand {
    space_id: SpaceId,
    call: String,
    started_at: UnixTime,
}

shoal_store::stored_record! {
    pub(crate) EditReportKind(StoredEditReport) kind space_edit_reports {
        const REFERENCES: &'static [Reference<StoredEditReport>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |report| Some(Key::new(report.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredEditReport>] = &[REPORTS_BY_SPACE];

        fn key(report: &StoredEditReport) -> Key {
            Key::of(&[report.space_id.as_str(), &report.path])
        }

        fn space(report: &StoredEditReport) -> Option<SpaceId> {
            Some(report.space_id.clone())
        }

        fn affects(_state: &State, _report: &StoredEditReport) -> Vec<Affected> {
            Vec::new()
        }
    }
    schema = crate::SCHEMA;
    writer = EditReportWriter;
    samples = vec![StoredEditReport {
        space_id: "work".into(),
        path: "src/lib.rs".into(),
        at: UnixTime::from_seconds(1_795_721_037),
    }];
}

const REPORTS_BY_SPACE: Index<StoredEditReport> = Index {
    name: "by_space",
    key: |report| Some(Key::new(report.space_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredEditReport {
    space_id: SpaceId,
    path: String,
    at: UnixTime,
}

pub(super) fn base(state: &State, space: &SpaceId) -> Option<String> {
    let base = state.get::<BaseKind>(&Key::new(space.as_str()))?;
    Some(base.tree.clone())
}

pub fn set_base(tx: &Write<'_>, space: &SpaceId, tree: &str) -> Result<()> {
    let base = StoredBase {
        space_id: space.clone(),
        tree: tree.to_owned(),
    };
    tx.put(&BaseWriter::new(), base);
    Ok(())
}

pub(super) fn commands(state: &State, space: &SpaceId) -> Vec<(String, UnixTime)> {
    (state.find::<CommandKind>(&COMMANDS_BY_SPACE, &Key::new(space.as_str())))
        .map(|command| (command.call.clone(), command.started_at))
        .collect()
}

pub(super) fn start_command(
    tx: &Write<'_>,
    space: &SpaceId,
    call: &str,
    at: UnixTime,
) -> Result<()> {
    let command = StoredCommand {
        space_id: space.clone(),
        call: call.to_owned(),
        started_at: at,
    };
    tx.put(&CommandWriter::new(), command);
    Ok(())
}

pub(super) fn end_command(tx: &Write<'_>, space: &SpaceId, call: &str) -> Result<()> {
    tx.remove(&CommandWriter::new(), &Key::of(&[space.as_str(), call]));
    Ok(())
}

/// No hook will report the end of a command that still runs once its agent's
/// turn ended.
pub fn end_commands(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    for (call, _) in commands(&tx.state(), space) {
        end_command(tx, space, &call)?;
    }
    Ok(())
}

pub(super) fn edited_since(state: &State, space: &SpaceId, since: UnixTime) -> Vec<String> {
    let reports = (state.find::<EditReportKind>(&REPORTS_BY_SPACE, &Key::new(space.as_str())))
        .map(|report| (report.path.clone(), report.at))
        .collect();
    reported_since(reports, since)
}

fn reported_since(reports: Vec<(String, UnixTime)>, since: UnixTime) -> Vec<String> {
    (reports.into_iter())
        .filter_map(|(path, at)| (at >= since).then_some(path))
        .collect()
}

pub(super) fn report_edit(tx: &Write<'_>, space: &SpaceId, path: &str, at: UnixTime) -> Result<()> {
    let report = StoredEditReport {
        space_id: space.clone(),
        path: path.to_owned(),
        at,
    };
    tx.put(&EditReportWriter::new(), report);
    Ok(())
}

#[cfg(test)]
mod tests;
