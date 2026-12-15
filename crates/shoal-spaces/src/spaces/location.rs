//! The spaces the caller sees across the joined machines of the hub, and
//! where those a request names run.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_daemon_base::callers::reach::{Answer, Need, Question, Reading};
use std::collections::{HashSet, VecDeque};

use anyhow::{Context as _, Result};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        MachineSelector, Member,
        directory::{HubView, Listed},
    },
    model::{Everywhere, HiddenSpaces, Located, Offer, Space, Spaces as Listing},
    protocol::Operation,
    space_names::SpaceSelector,
};

use crate::{
    log,
    scope::{Caller, unreached},
};
use shoal_protocol::approvals::OutsideReach;

impl Spaces {
    /// The spaces for which `caller` answers yes to `question`: this
    /// machine's as a listing shows them, with the built-in spaces where
    /// `here` shows hidden spaces, unless `here` is none, and the other
    /// machines' as the hub lists them, or why the hub could not be asked,
    /// each marked where the caller controls it. With `acting`, the request
    /// a picker offers them for, the daemon of the machine each runs on
    /// judges it. Then none of the other machines' are listed for a request
    /// that stays on this one.
    pub async fn spaces_everywhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        here: Option<HiddenSpaces>,
        question: Question,
        acting: Option<&Operation>,
    ) -> Result<Everywhere> {
        let mut listed = match here.is_some() || acting.is_some() {
            true => self.listed_spaces(daemon, caller, question).await?,
            false => Vec::new(),
        };
        if here == Some(HiddenSpaces::Shown) {
            listed.extend(
                self.built_in_spaces_in_reach(daemon, caller, question)
                    .await?,
            );
        }
        let offers = match acting {
            Some(acting) => self.judged_here(daemon, caller, acting, &listed).await,
            None => Vec::new(),
        };
        let mut everywhere = Everywhere {
            controlled: self.controlled_here(daemon, caller, &listed).await?,
            offers: (offers.into_iter())
                .map(|judged| (judged.space, judged.offer))
                .collect(),
            ..Everywhere::default()
        };
        if here.is_some() {
            everywhere.here = Listing(listed);
        }
        if acting.is_some_and(|acting| !acting.reaches_other_machines()) {
            return Ok(everywhere);
        }
        match daemon.hub().hub_view(caller, question).await {
            Ok(elsewhere) => everywhere.elsewhere = elsewhere,
            Err(error) => everywhere.unreachable = Some(format!("{error:#}")),
        }
        mark_controlled_elsewhere(daemon, caller, &mut everywhere).await?;
        if let (Some(acting), Some(view)) = (acting, &everywhere.elsewhere) {
            let judged = self.offers_elsewhere(daemon, caller, acting, view).await;
            everywhere.offers.extend(judged);
            let need = daemon.operations().need(acting);
            lacking_where_unjudged(&mut everywhere, need);
        }
        Ok(everywhere)
    }

    /// The spaces of `listed`, this machine's, that `caller` controls.
    async fn controlled_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        listed: &[Space],
    ) -> Result<HashSet<SpaceId>> {
        if listed.is_empty() {
            return Ok(HashSet::new());
        }
        let reach = (daemon.coordination())
            .reach(daemon.coordination_daemon(), caller, Need::Control)
            .await?;
        Ok((listed.iter())
            .map(|space| &space.id)
            .filter(|id| reach.takes(id))
            .cloned()
            .collect())
    }

    /// Here, with its record, else on the other joined machine the hub
    /// lists it on, among the spaces `caller` reads. Refused as absent when
    /// neither has it, naming a removed space it names by ID.
    pub async fn locate_space(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<Located> {
        if let Some(space) = self.seen_here(daemon, caller, selector).await? {
            return Ok(Located::Here(Box::new(space)));
        }
        // A space here outside the scope needs no hub to ask to reach it.
        if let Some(outside) =
            (self.outside_here(daemon, caller, selector, Lookup::AnyRequest)).await?
        {
            return Err(outside);
        }
        let view = (daemon.hub().hub_view(caller, Question::Read).await)
            .with_context(|| format!("no space {selector} here, and the hub cannot be asked"))?;
        if let Some(view) = &view
            && let Some(listed) = view.selected(selector).map_err(anyhow::Error::msg)?
        {
            return Ok(located_elsewhere(view, listed));
        }
        Err(self
            .unseen(daemon, caller, selector, Lookup::AnyRequest)
            .await?)
    }

    /// The refusal of a space here that `selector` names outside `caller`'s
    /// scope, where the caller's command may ask to reach it for `lookup`.
    pub(crate) async fn outside_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        lookup: Lookup,
    ) -> Result<Option<anyhow::Error>> {
        let Ok(space) = self.space(selector).await else {
            return Ok(None);
        };
        asking_to_reach(daemon, caller, &space.id, selector, lookup).await
    }

    /// The refusal of `selector`, which names no space `caller` finds for
    /// `lookup`: as outside its scope where it names a space here or on
    /// another machine that the caller's command may ask to reach for it,
    /// else as missing, which tells nothing of the spaces outside its scope.
    pub(crate) async fn unseen(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        lookup: Lookup,
    ) -> Result<anyhow::Error> {
        let stances = (daemon.coordination())
            .stances(daemon.coordination_daemon(), caller)
            .await?;
        let asks = (lookup.questions().iter()).any(|question| stances.proposes(*question));
        let found = match asks {
            true => self.space_anywhere(daemon, selector).await.ok(),
            false => None,
        };
        let asking = match found {
            Some(found) => asking_to_reach(daemon, caller, found.id(), selector, lookup).await?,
            None => None,
        };
        match asking {
            Some(asking) => Ok(asking),
            None => Ok(self.missing_space(selector).await),
        }
    }

    /// With `machines`, every space of those joined machines. With `below`,
    /// the spaces below each on every machine, each once and after the space
    /// above it. A hub that cannot be asked leaves out the other machines'
    /// spaces below.
    pub async fn select_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selectors: &[SpaceSelector],
        machines: &[MachineSelector],
        below: bool,
    ) -> Result<Vec<Located>> {
        let roots = match machines.is_empty() {
            true => self.located(daemon, caller, selectors).await?,
            false => self.spaces_on(daemon, caller, machines).await?,
        };
        // Without the spaces below, the walk only drops repeated roots.
        let tree = match below {
            true => Tree {
                here: daemon
                    .coordination()
                    .visible_spaces(
                        daemon.coordination_daemon(),
                        caller,
                        Need::ReadControlled(Reading::Only),
                    )
                    .await?,
                view: self.view_below(daemon, caller).await,
            },
            false => Tree {
                here: Vec::new(),
                view: None,
            },
        };
        Ok(tree.walk(roots))
    }

    async fn located(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selectors: &[SpaceSelector],
    ) -> Result<Vec<Located>> {
        let mut located = Vec::new();
        // Every space outside the scope is refused together, so that the
        // command asks to reach them all at once.
        let mut outside: Option<OutsideReach> = None;
        for selector in selectors {
            match self.locate_space(daemon, caller, selector).await {
                Ok(space) => located.push(space),
                Err(error) => match (error.downcast::<OutsideReach>(), &mut outside) {
                    (Ok(refused), Some(all)) => all.join(refused),
                    (Ok(refused), None) => outside = Some(refused),
                    (Err(error), _) => return Err(error),
                },
            }
        }
        match outside {
            Some(outside) => Err(outside.into()),
            None => Ok(located),
        }
    }

    /// This machine's leave out the caller's own; another's are as the hub
    /// lists them. Only a machine named by number, name or ID needs the hub.
    async fn spaces_on(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        machines: &[MachineSelector],
    ) -> Result<Vec<Located>> {
        let view = match machines
            .iter()
            .all(|machine| *machine == MachineSelector::This)
        {
            true => None,
            false => Some(
                (daemon.hub().hub_view(caller, Question::Control).await?).context(
                    "this machine joined no network, so it runs every space it has; name no machine",
                )?,
            ),
        };
        let mut found = Vec::new();
        for machine in machines {
            match other_machine(view.as_ref(), machine)? {
                None => found.extend(self.reached_here(daemon, caller).await?),
                Some((view, id)) => found.extend(listed_on(view, id)),
            }
        }
        Ok(found)
    }

    /// Leaves out the caller's own, as it may restart or stop these.
    pub async fn reached_here(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<Vec<Located>> {
        let visible = daemon
            .coordination()
            .visible_spaces(
                daemon.coordination_daemon(),
                caller,
                Need::ReadControlled(Reading::Only),
            )
            .await?;
        let reached = daemon
            .coordination()
            .spaces_below(daemon.coordination_daemon(), caller, visible)
            .await?;
        Ok((reached.into_iter())
            .map(|space| Located::Here(Box::new(space)))
            .collect())
    }

    async fn seen_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<Option<Space>> {
        let spaces = daemon
            .coordination()
            .visible_spaces(
                daemon.coordination_daemon(),
                caller,
                Need::Read(Reading::Only),
            )
            .await?;
        Ok((spaces.into_iter()).find(|space| selector.selects(&space.id, space.number)))
    }

    /// A walk down the tree crosses into it. None, logged, while the hub
    /// cannot be asked.
    async fn view_below(&self, daemon: &dyn Daemon, caller: &Caller) -> Option<HubView> {
        match daemon.hub().hub_view(caller, Question::Control).await {
            Ok(view) => view,
            Err(error) => {
                log!("the other machines' spaces below are left out: {error:#}");
                None
            }
        }
    }
}

/// What a lookup of a space finds it for, which decides what its refusal
/// asks to reach the space for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// Any request, one that reads the space or one that controls it, so its
    /// refusal asks to read, or else to control.
    AnyRequest,
    /// A request that controls the space.
    Control,
}

impl Lookup {
    /// The questions its refusal may ask under, in order.
    pub(crate) fn questions(self) -> &'static [Question] {
        match self {
            Self::AnyRequest => &[Question::Read, Question::Control],
            Self::Control => &[Question::Control],
        }
    }
}

/// The refusal of the space `id`, which `selector` names, as one `caller`'s
/// command may ask to reach for `lookup`; none where it may ask for none of
/// its questions.
async fn asking_to_reach(
    daemon: &dyn Daemon,
    caller: &Caller,
    id: &SpaceId,
    selector: &SpaceSelector,
    lookup: Lookup,
) -> Result<Option<anyhow::Error>> {
    let (coordination, at) = (daemon.coordination(), daemon.coordination_daemon());
    for &question in lookup.questions() {
        if let Answer::Ask(_) = coordination.answer(at, caller, id, question).await? {
            let refused = coordination.outside_scope(at, caller, id, unreached(selector), question);
            return Ok(Some(refused.await?));
        }
    }
    Ok(None)
}

/// Mark as lacking each other machine's space of `everywhere` that no
/// daemon judged, as while its machine is offline, where a request that
/// needs `need` could not take it: one the caller does not control, for a
/// request that asks the control question.
fn lacking_where_unjudged(everywhere: &mut Everywhere, need: Need) {
    if need.question() != Question::Control {
        return;
    }
    let Some(view) = &everywhere.elsewhere else {
        return;
    };
    let unjudged: Vec<SpaceId> = (view.directory.spaces.iter())
        .map(|listed| &listed.space.id)
        .filter(|id| !everywhere.offers.contains_key(*id) && !everywhere.controlled.contains(*id))
        .cloned()
        .collect();
    for id in unjudged {
        everywhere.offers.insert(id, Offer::Lacking);
    }
}

/// Mark the other machines' spaces of `everywhere` that `caller` controls,
/// and leave out the threads and approval requests of the others.
async fn mark_controlled_elsewhere(
    daemon: &dyn Daemon,
    caller: &Caller,
    everywhere: &mut Everywhere,
) -> Result<()> {
    let Some(view) = &mut everywhere.elsewhere else {
        return Ok(());
    };
    let controlled = (daemon.hub())
        .answered_in(caller, view, Question::Control)
        .await?;
    asking_only_where_controlled(view, &controlled);
    everywhere.controlled.extend(controlled);
    Ok(())
}

/// Leave out the threads and approval requests of the spaces of `view` the
/// caller does not control, which it reads without answering or deciding
/// them.
fn asking_only_where_controlled(view: &mut HubView, controlled: &HashSet<SpaceId>) {
    for listed in &mut view.directory.spaces {
        if !controlled.contains(&listed.space.id) {
            listed.space.threads.clear();
            listed.space.approvals.clear();
        }
    }
}

/// This machine's spaces the caller sees, and the other machines' the hub
/// lists.
pub struct Tree {
    pub here: Vec<Space>,
    pub view: Option<HubView>,
}

impl Tree {
    /// Each once and after the space above it, crossing between machines as
    /// often as the tree does.
    pub fn walk(&self, roots: Vec<Located>) -> Vec<Located> {
        let mut queue = VecDeque::from(roots);
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        while let Some(next) = queue.pop_front() {
            if seen.insert(next.id().clone()) {
                queue.extend(self.children(next.id()));
                found.push(next);
            }
        }
        found
    }

    /// On every machine.
    fn children(&self, id: &SpaceId) -> Vec<Located> {
        let here = (self.here.iter())
            .filter(|space| self.parent_of(space) == Some(id))
            .map(|space| Located::Here(Box::new(space.clone())));
        let elsewhere = self.view.iter().flat_map(|view| {
            (view.directory.spaces.iter())
                .filter(|listed| &listed.space.parent == id)
                .map(|listed| located_elsewhere(view, listed))
        });
        here.chain(elsewhere).collect()
    }

    /// Here, or elsewhere, as the hub lists this machine's spaces below
    /// another machine's.
    fn parent_of<'a>(&'a self, space: &'a Space) -> Option<&'a SpaceId> {
        if let Some(parent) = &space.parent {
            return Some(&parent.id);
        }
        let below_elsewhere = self.view.iter().flat_map(|view| &view.below_elsewhere);
        (below_elsewhere.into_iter())
            .find(|(below, _)| below == &space.id)
            .map(|(_, parent)| parent)
    }
}

/// The machine `machine` names in `view` and its ID, where that is another
/// than this one; none for this machine.
fn other_machine<'a>(
    view: Option<&'a HubView>,
    machine: &MachineSelector,
) -> Result<Option<(&'a HubView, &'a MemberId)>> {
    let (Some(view), MachineSelector::Named(named)) = (view, machine) else {
        return Ok(None);
    };
    let member = (view.directory.named_machine(named)).map_err(anyhow::Error::msg)?;
    Ok((member.id != view.machine).then_some((view, &member.id)))
}

fn listed_on<'a>(view: &'a HubView, machine: &'a MemberId) -> impl Iterator<Item = Located> + 'a {
    (view.directory.spaces.iter())
        .filter(move |listed| &listed.machine == machine)
        .map(|listed| located_elsewhere(view, listed))
}

/// A machine the hub's members leave out is one never seen.
fn located_elsewhere(view: &HubView, listed: &Listed) -> Located {
    let machine = (view.directory.machine(&listed.machine).cloned())
        .unwrap_or_else(|| Member::unlisted(listed.machine.clone()));
    Located::Elsewhere {
        space: Box::new(listed.clone()),
        machine: Box::new(machine),
    }
}

#[cfg(test)]
mod tests;
