use anyhow::{Context as _, Result};
use shoal_forge_types::items::link::{ItemKind as ForgeKind, LinkKind};
use shoal_forge_types::items::list::StateFilter;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Relation;
use shoal_protocol::progress::RecordedBlocker;
use shoal_protocol::state::BlockerKind;
use shoal_protocol::status_lines::{
    Blocking, LinkedPr, MachineLine, PrState, RepositoryLine, SpaceLine,
};
use shoal_selectors::Selector;

use super::Describing;
use crate::daemon::{FoundMachine, Measured, Place, SpaceFacts};
use crate::sets::graph;

impl Describing<'_> {
    pub(super) async fn space(&self, id: &SpaceId) -> Result<SpaceLine> {
        let facts = self.facts(id).await?;
        let machine = (facts.machine.as_ref())
            .and_then(|id| self.graph.machine(id))
            .and_then(FoundMachine::number)
            .map(Selector::Machine);
        let mut prs = Vec::new();
        for url in own_prs(&facts) {
            prs.extend(self.linked_pr(url).await);
        }
        Ok(SpaceLine {
            name: facts.name.clone(),
            worktree: facts.worktree,
            mode: facts.mode.clone(),
            agent: facts.agent.clone(),
            status: facts.status,
            machine,
            prs,
            blockers: facts
                .blockers
                .iter()
                .map(|blocker| self.blocking(blocker))
                .collect(),
        })
    }

    pub(crate) async fn facts(&self, id: &SpaceId) -> Result<SpaceFacts> {
        Ok(match self.graph.space(id) {
            Some(facts) => facts.clone(),
            None => (self.daemon.spaces().facts(id).await?)
                .with_context(|| format!("space {id} is gone"))?,
        })
    }

    /// A PR of a repository this machine does not read the forge of keeps
    /// no state, and one of a repository no machine registers is left out.
    async fn linked_pr(&self, url: &ItemRef) -> Option<LinkedPr> {
        let number = self.graph.repository_of(url)?;
        let candidate = graph::item_candidate(number, url.clone(), Vec::new());
        let read = async {
            let registered = self.graph.repository(number).context("unregistered")?;
            if !registered.here {
                return Ok(None);
            }
            let read = self.numbered_pr(&registered.repository.id, url.number().get());
            Ok::<_, anyhow::Error>(Some(read.await?.line.state))
        };
        let state = match read.await {
            Ok(state) => state.unwrap_or_default(),
            Err(error) => PrState {
                error: Some(format!("{error:#}")),
                ..PrState::default()
            },
        };
        Some(LinkedPr {
            selector: self.reader.read(candidate.selector),
            state,
        })
    }

    fn blocking(&self, blocker: &RecordedBlocker) -> Blocking {
        let named = || Blocking::Named {
            name: blocker.cause(),
        };
        let link = match blocker.kind {
            BlockerKind::Space => {
                let id = SpaceId::from(blocker.target.clone());
                return match self.graph.space(&id) {
                    Some(space) => Blocking::Entity {
                        selector: Selector::Space(space.number),
                    },
                    None => named(),
                };
            }
            BlockerKind::Issue => LinkKind::Issue,
            BlockerKind::Pr => LinkKind::Pr,
            BlockerKind::CiRun => LinkKind::Ci,
            BlockerKind::Launch | BlockerKind::Setup => return named(),
        };
        let Ok(url) = ItemRef::parse_kind(link, &blocker.target) else {
            return named();
        };
        match self.graph.repository_of(&url) {
            Some(number) => Blocking::Entity {
                selector: self
                    .reader
                    .read(graph::item_candidate(number, url, Vec::new()).selector),
            },
            None => named(),
        }
    }

    pub(super) async fn machine(&self, id: &MemberId) -> Result<MachineLine> {
        let machine = (self.graph.machine(id)).with_context(|| format!("machine {id} is gone"))?;
        let runs =
            |space: &&&SpaceFacts| (space.state.as_ref()).is_some_and(|state| state.agent.runs());
        let Measured {
            memory_free,
            paused,
        } = match &machine.place {
            Place::Network { reported, .. } => reported.clone(),
            Place::Alone => self.daemon.machines().measure().await?,
        };
        Ok(MachineLine {
            name: machine.name.clone(),
            online: machine.online,
            agents: self.graph.on_machine(id).iter().filter(runs).count(),
            memory_free,
            paused,
        })
    }

    pub(super) async fn repository(&self, number: RepositoryNumber) -> Result<RepositoryLine> {
        let registered = (self.graph.repository(number))
            .with_context(|| format!("{} is not registered", Selector::Repository(number)))?;
        let listed = match registered.here {
            true => {
                let id = &registered.repository.id;
                let forge = self.daemon.forge();
                let listed = forge.items(self.caller, id, ForgeKind::Pr, StateFilter::Open);
                Some(listed.await?)
            }
            false => None,
        };
        Ok(RepositoryLine {
            name: registered.repository.name.clone(),
            spaces: self.graph.in_repository(number).len(),
            open_prs: listed.as_ref().map(|listed| listed.members.len()),
            more_prs: listed.is_some_and(|listed| !listed.complete),
        })
    }
}

fn own_prs(facts: &SpaceFacts) -> impl Iterator<Item = &ItemRef> {
    (facts.links.iter())
        .filter(|(relation, url)| *relation != Relation::Related && url.kind() == LinkKind::Pr)
        .map(|(_, url)| url)
}
