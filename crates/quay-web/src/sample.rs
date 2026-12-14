//! Sample records that stand in for Shoal until the web client reaches it
//! through the gateway, as `docs/design/quay.md` says.
use quay_core::{
    Msg, effects::DaemonEffect, removals::Removal, replica::Source, starts::StartChoices,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    demos::Running,
    launches::settling::ModeOption,
    removal::UnsavedWork,
    subscriptions::{Update, records::Record},
    time::UnixTime,
    transcripts::{FollowedSession, events::SessionEvents},
};

const RECORDS: &str = include_str!("../sample/records.json");
const OPEN_ITEMS: &str = include_str!("../sample/open_items.json");
const SESSION: &str = include_str!("../sample/session.json");
const DEMOS: &str = include_str!("../sample/demos.json");
const DIFF: &str = include_str!("../sample/workspace.diff");

/// The time the sample's records were current, which their times are read
/// against.
const NOW: i64 = 1_800_000_000;

/// The space the sample opens on.
const FIRST_SPACE: &str = "s1";

/// What answers the core's daemon effects from the sample.
#[derive(Debug)]
pub struct Sample {
    records: Vec<Record>,
    open_items: Vec<Record>,
    session: FollowedSession,
    events: SessionEvents,
    demos: Vec<Running>,
}

#[derive(serde::Deserialize)]
struct SampleSession {
    session: FollowedSession,
    events: SessionEvents,
}

impl Sample {
    /// The sample, or which of its files no longer reads as the protocol's
    /// records.
    pub fn load() -> Result<Self, String> {
        let session: SampleSession = parse("session.json", SESSION)?;
        Ok(Self {
            records: parse("records.json", RECORDS)?,
            open_items: parse("open_items.json", OPEN_ITEMS)?,
            session: session.session,
            events: session.events,
            demos: parse("demos.json", DEMOS)?,
        })
    }

    pub fn now(&self) -> UnixTime {
        UnixTime::from_seconds(NOW)
    }

    pub fn first_space(&self) -> SpaceId {
        FIRST_SPACE.to_owned().into()
    }

    /// What Shoal would report for `effect`.
    pub fn answer(&self, effect: DaemonEffect) -> Vec<Msg> {
        match effect {
            DaemonEffect::Subscribe { .. } => {
                vec![self.snapshot(Source::local(), self.records.clone())]
            }
            DaemonEffect::FollowOpenItems { repository } => {
                let items = self.open_items_of(&repository);
                vec![self.snapshot(Source::open_items(&repository), items)]
            }
            DaemonEffect::Write { id, .. } => vec![Msg::WriteRefused {
                id,
                reason: "The sample has no Shoal to send this to".to_owned(),
            }],
            DaemonEffect::ReadStartChoices { repository } => vec![Msg::StartChoicesRead {
                repository,
                choices: start_choices(),
            }],
            DaemonEffect::CheckRemoval { space } => vec![Msg::RemovalChecked {
                result: Ok(Box::new(removal_of(&space))),
                space,
            }],
            DaemonEffect::LoadDiff { space, load } => vec![Msg::DiffLoaded {
                space,
                load,
                result: Ok(DIFF.to_owned()),
            }],
            DaemonEffect::LoadFiles { space, load } => vec![Msg::FilesLoaded {
                space,
                load,
                result: Ok(Vec::new()),
            }],
            DaemonEffect::LoadDemos { space, load } => {
                let demos = (self.demos.iter())
                    .filter(|demo| demo.workspace_id == space)
                    .cloned()
                    .collect();
                vec![Msg::DemosLoaded {
                    space,
                    load,
                    result: Ok(demos),
                }]
            }
            DaemonEffect::ForwardDemo { space, name } => vec![Msg::DemoForwarded {
                space,
                name,
                result: Err("The sample forwards no demo".to_owned()),
            }],
            DaemonEffect::FollowSession { space } => self.session_of(space),
            DaemonEffect::ReadSessionPage { space, read } => vec![Msg::SessionPageRead {
                space,
                file: read.file,
                result: Err("The sample holds the whole session".to_owned()),
            }],
            DaemonEffect::StopOpenItems { .. }
            | DaemonEffect::StopForward { .. }
            | DaemonEffect::StopSession => Vec::new(),
        }
    }

    fn snapshot(&self, source: Source, records: Vec<Record>) -> Msg {
        Msg::Records {
            source,
            update: Update::Snapshot {
                records,
                resynced: false,
            },
            at: self.now(),
        }
    }

    fn open_items_of(&self, repository: &RepositoryId) -> Vec<Record> {
        (self.open_items.iter())
            .filter(|record| match record {
                Record::OpenItems(items) => items.repository_id == *repository,
                Record::OpenItem(item) => item.repository_id == *repository,
                _ => false,
            })
            .cloned()
            .collect()
    }

    fn session_of(&self, space: SpaceId) -> Vec<Msg> {
        if self.session.space != space {
            return Vec::new();
        }
        vec![
            Msg::SessionFollowed {
                space: space.clone(),
                session: Box::new(self.session.clone()),
            },
            Msg::SessionEvents {
                space,
                events: self.events.clone(),
            },
        ]
    }
}

/// What removing a workspace with unsaved files takes.
fn removal_of(space: &SpaceId) -> Removal {
    Removal {
        space: space.clone(),
        losses: vec![
            "Deletes uncommitted changes or untracked files.".to_owned(),
            "`shoal restore` brings them back until the checkpoint expires.".to_owned(),
            "Stops its agent. `shoal restore` brings the thread back.".to_owned(),
        ],
        changed_files: vec![" M src/cache.rs".to_owned(), "?? notes.md".to_owned()],
        unsaved: UnsavedWork::All,
        pooled: false,
    }
}

/// What a default Shoal with two agents installed offers a new thread.
fn start_choices() -> StartChoices {
    let mode = |name: &str, worktree| ModeOption {
        name: name.into(),
        worktree,
        branch: worktree,
        repository: true,
    };
    let agents = ["claude", "codex"].map(|name| name.parse().expect("an agent's name"));
    StartChoices {
        modes: vec![
            mode("worker", true),
            mode("plan", false),
            mode("chat", false),
        ],
        default_agent: agents.first().cloned(),
        installed: agents.into(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(file: &str, json: &str) -> Result<T, String> {
    serde_json::from_str(json)
        .map_err(|error| format!("The sample's {file} does not read: {error}"))
}

#[cfg(test)]
mod tests;
