//! Telling both sides when a space comes to work an issue that other spaces
//! work. Sibling agents cannot reach each other, so each side's coordinator,
//! or else the user, hears of it too.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_daemon_base::{
    alerts::{About, AlertKind},
    log,
};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::issue::Worker;
use shoal_store::tree::{self, OwnAgents};

use super::Sharing;
use crate::{Links, daemon::Daemon};

/// Who hears of a space's events in place of its agent's coordinator.
#[derive(Debug, PartialEq, Eq)]
enum Coordinator {
    /// The agent of this machine's space.
    Here(SpaceId),
    /// The space above runs on another machine.
    Elsewhere,
    User,
}

/// A space that works the issue, with who coordinates it.
struct Party {
    worker: Worker,
    coordinator: Coordinator,
}

impl Sharing {
    /// What the claiming space did, as the alerts say it.
    fn cause(self) -> &'static str {
        match self {
            Self::Asked(_) => "took it on with --yes",
            Self::Carried => "brought it back through a restore or a move",
        }
    }
}

impl Links {
    /// Tell the space `id`, which just took on `url` as `sharing` says, and
    /// each of `others`, which work it too, with their coordinators.
    pub(super) async fn tell_overlaps(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        url: &ItemRef,
        others: &[Worker],
        sharing: Sharing,
    ) {
        let parties = match self.overlap_parties(daemon, id, others).await {
            Ok(parties) => parties,
            Err(error) => {
                log!("cannot tell the spaces that share {url}: {error:#}");
                return;
            }
        };
        let (claimer, others) = parties;
        for other in &others {
            tell_pair(daemon, url, &claimer, other, sharing.cause()).await;
        }
    }

    /// The claiming space `id` and `others`, each with its coordinator.
    async fn overlap_parties(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        others: &[Worker],
    ) -> Result<(Party, Vec<Party>)> {
        let agents = daemon.own_agents().await?;
        let (id, others) = (id.to_owned(), others.to_vec());
        self.store
            .read(move |db| {
                let worker = super::workers::space_worker(db, &id)?;
                let claimer = party(db, worker, &agents)?;
                let others = (others.into_iter())
                    .map(|worker| party(db, worker, &agents))
                    .collect::<Result<_>>()?;
                Ok((claimer, others))
            })
            .await
    }
}

/// Tell `claimer`, which `cause` says how it took on `url`, and `other`,
/// which works it too, each through its own agent and its coordinator, and
/// a coordinator they share once.
async fn tell_pair(
    daemon: &dyn Daemon,
    url: &ItemRef,
    claimer: &Party,
    other: &Party,
    cause: &str,
) {
    let kind = AlertKind::IssueShared;
    let (me, them) = (&claimer.worker, &other.worker);
    let mine = format!("{them} also works {url}; this space {cause}.");
    daemon.tell_space(&me.id, kind, mine).await;
    let theirs = format!("{me} now also works {url}; it {cause}.");
    daemon.tell_space(&them.id, kind, theirs).await;
    let pair = format!("{me} and {them} both work {url}; {me} {cause}.");
    daemon.notify_about(about(me), kind, pair.clone()).await;
    let shared =
        claimer.coordinator == other.coordinator && claimer.coordinator != Coordinator::Elsewhere;
    if !shared {
        daemon.notify_about(about(them), kind, pair).await;
    }
}

fn about(worker: &Worker) -> About {
    About {
        name: Some(worker.name.clone()),
        id: Some(worker.id.clone()),
        subject: None,
    }
}

fn party(db: &Connection, worker: Worker, agents: &OwnAgents) -> Result<Party> {
    let coordinator = coordinator(db, &worker.id, agents)?;
    Ok(Party {
        worker,
        coordinator,
    })
}

/// Who coordinates the space `id`, where `agents` are the spaces with an
/// agent of their own.
fn coordinator(db: &Connection, id: &SpaceId, agents: &OwnAgents) -> Result<Coordinator> {
    let here: Option<SpaceId> = db
        .query_row(
            &format!(
                "{} SELECT id FROM up WHERE depth > 0 AND {} ORDER BY depth LIMIT 1",
                tree::up("true"),
                tree::has_own_agent("up.id")
            ),
            params![id, agents.parameter()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match here {
        Some(id) => Coordinator::Here(id),
        None if tree::first_absent_above(db, id)?.is_some() => Coordinator::Elsewhere,
        None => Coordinator::User,
    })
}
