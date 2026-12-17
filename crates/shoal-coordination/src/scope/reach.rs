//! Whether a caller reads and whether it controls a space, as
//! [`Stances::answer`] decides from the daemon's state. Another machine
//! vouches for its own callers' answers.
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_daemon_base::callers::reach::worktrees::{
    AccessedWorktree, Decision, Giving, Removal as WorktreeRemoval,
};
use shoal_daemon_base::callers::reach::{
    Answer, Need, Placement, Question, Reason, Stances, Target, Verdict,
};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::model::Access;

use super::{Caller, Requester};
use crate::config::permissions::Acting;
use crate::model::Space;
use crate::notifications::Source;
use shoal_protocol::approvals::{OutsideReach, Reached};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::ThreadSpace;

impl Coordination {
    /// What `caller` holds toward each question: the answers its machine
    /// vouches for, else its `Requester` answers and its space's
    /// permissions, which its mode resolves in the global config for a chat
    /// without a repository.
    pub async fn stances(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<Stances> {
        if let Some(vouched) = &caller.vouched {
            return Ok(Stances::vouched(vouched));
        }
        let permissions = self.caller_permissions(daemon, caller, None).await?;
        Ok(Stances::new(&permissions, |question| match question {
            Question::Read => caller.reads_every_space(),
            Question::Control => caller.controls_every_space(),
        }))
    }

    /// `caller` without the spaces an approval let its command take for a
    /// question once that question's permission no longer proposes, as a
    /// config change may revoke an approval's actions while its command
    /// runs.
    pub(super) async fn honoring_reach(
        &self,
        daemon: &dyn Daemon,
        mut caller: Caller,
    ) -> Result<Caller> {
        let Some(grant) = &caller.granted else {
            return Ok(caller);
        };
        if !Question::ALL
            .into_iter()
            .any(|question| grant.takes_any(question))
        {
            return Ok(caller);
        }
        let stances = self.stances(daemon, &caller).await?;
        if let Some(grant) = &mut caller.granted {
            for question in Question::ALL {
                if stances.of(question).key != Acting::Propose {
                    grant.drop_taken(question);
                }
            }
        }
        Ok(caller)
    }

    /// The answer to `question` for `caller` and the space `id`, through
    /// the spaces above it on other machines too.
    pub async fn answer(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        question: Question,
    ) -> Result<Answer> {
        // Its own subtree and its grants first, which take no permission.
        let here = self.placement_here(caller, id).await?;
        if here.within(question) {
            return Ok(Answer::Yes);
        }
        let stances = self.stances(daemon, caller).await?;
        let answer = stances.answer(question, here);
        if answer == Answer::Yes {
            return Ok(answer);
        }
        let elsewhere = self.placement_elsewhere(daemon, caller, id).await;
        Ok(stances.answer(question, here.or(elsewhere)))
    }

    /// What a request of `caller` that needs `need` of the space `id` may
    /// do there, through the spaces above it on other machines too.
    pub async fn meets(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        need: Need,
    ) -> Result<Verdict> {
        // Its own subtree and its grants first, which take no permission.
        let mut target = Target {
            placement: self.placement_here(caller, id).await?,
            own: id == &caller.space_id,
            reads_worktree: false,
        };
        if let Some(settled) = need.settled(&target) {
            return Ok(settled);
        }
        let stances = self.stances(daemon, caller).await?;
        if stances.meets(need, target) == Verdict::Yes {
            return Ok(Verdict::Yes);
        }
        target.placement =
            (target.placement).or(self.placement_elsewhere(daemon, caller, id).await);
        target.reads_worktree = (daemon.spaces().read_spaces(&caller.space_id).await?).contains(id);
        Ok(stances.meets(need, target))
    }

    /// What a request of `caller` that needs `need` of the space `id`,
    /// which another joined machine runs, may do there, as the hub lists the
    /// tree.
    pub(super) async fn meets_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        need: Need,
    ) -> Result<Verdict> {
        let within = (daemon.hub())
            .reaches_elsewhere(caller, id, need.question())
            .await?;
        let target = Target {
            placement: Placement {
                own_subtree: within,
                ..Placement::default()
            },
            own: id == &caller.space_id,
            reads_worktree: false,
        };
        match need.settled(&target) {
            Some(settled) => Ok(settled),
            None => self.meets(daemon, caller, id, need).await,
        }
    }

    /// Refuse `caller` the space `selector` names unless its request meets
    /// `need` there, and name the space by ID. A caller's own space on
    /// another machine, which vouches for it, is its own.
    pub async fn confine(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &mut SpaceSelector,
        need: Need,
    ) -> Result<()> {
        if caller.names_vouched_own(selector) {
            let verdict = need.settled(&Target::own()).unwrap_or(Verdict::Yes);
            return (self.enforce_verdict(daemon, &caller.space_id, &*selector, verdict)).await;
        }
        let space = daemon.spaces().space(selector).await?;
        (self.ensure_meets(daemon, caller, &space.id, need, &space.label())).await?;
        *selector = SpaceSelector::id(&space.id);
        Ok(())
    }

    /// Refuse `caller` the space `id`, named `named`, unless its request
    /// meets `need` there.
    pub async fn ensure_meets(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        need: Need,
        named: &impl std::fmt::Display,
    ) -> Result<()> {
        let verdict = self.meets(daemon, caller, id, need).await?;
        self.enforce_verdict(daemon, id, named, verdict).await
    }

    /// What `verdict` lets a request in the space `id`, named `named`, do:
    /// go on, or be refused as one its command may ask to take where the
    /// verdict asks, else naming who coordinates a space the caller reads
    /// but may not control.
    pub(super) async fn enforce_verdict(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        named: &impl std::fmt::Display,
        verdict: Verdict,
    ) -> Result<()> {
        let (asks, refusal) = match verdict {
            Verdict::Yes => return Ok(()),
            Verdict::Ask(question, refusal) => (Some(question), refusal),
            Verdict::No(refusal) => (None, refusal),
        };
        let message = refusal.reason.message(named);
        Err(match (asks, refusal.names_coordinator) {
            (Some(question), _) => OutsideReach::asking(question, id.clone(), &message).into(),
            (None, true) => anyhow::Error::msg(self.naming_coordinator(daemon, id, message).await),
            (None, false) => anyhow::Error::msg(message),
        })
    }

    /// Whether `caller` answers yes to `question` for `reached`: a space,
    /// or a worktree as [`Self::worktree_decision`] decides.
    pub async fn reaches_target(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        reached: &Reached,
        question: Question,
    ) -> Result<bool> {
        match reached {
            Reached::Space { space } => self.reaches(daemon, caller, space, question).await,
            Reached::Worktree { worktree } => {
                let decision = self.worktree_decision(daemon, caller, worktree, question);
                Ok(decision.await? == Decision::Yes)
            }
        }
    }

    /// What `caller` may do with `worktree` for `question`: read it, or
    /// control it, which write access and holds need.
    pub async fn worktree_decision(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        worktree: &WorktreeId,
        question: Question,
    ) -> Result<Decision> {
        let accessed = self.accessed_worktree(daemon, caller, worktree).await?;
        let stances = self.stances(daemon, caller).await?;
        Ok(match question {
            Question::Read => stances.reads_worktree(&accessed),
            Question::Control => stances.controls_worktree(&accessed),
        })
    }

    /// Refuse `caller` what needs `worktree`, saying `message`, unless it
    /// answers yes to `question` for it: as one its command may ask to take,
    /// by the worktree's ID, where its permission for the question proposes.
    pub async fn ensure_worktree(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        worktree: &WorktreeId,
        question: Question,
        message: String,
    ) -> Result<()> {
        let decision = self.worktree_decision(daemon, caller, worktree, question);
        enforced(decision.await?, message)
    }

    /// Refuse `caller` removing `worktree` for every space unless it reads
    /// the worktree and controls each space that holds it: as one its
    /// command may ask to take where its permissions propose. A holder it
    /// may not control releases the worktree itself.
    pub async fn ensure_removes_worktree(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        worktree: &WorktreeId,
    ) -> Result<()> {
        let accessed = self.accessed_worktree(daemon, caller, worktree).await?;
        let stances = self.stances(daemon, caller).await?;
        let reads = stances.reads_worktree(&accessed);
        enforced(reads, format!("you cannot read worktree {worktree}"))?;
        match stances.removes_worktree(&accessed) {
            WorktreeRemoval::Yes => Ok(()),
            WorktreeRemoval::Ask(asking) => {
                let message = format!("removing worktree {worktree} takes the spaces that hold it");
                Err(OutsideReach::asked(asking, &message).into())
            }
            WorktreeRemoval::Refused { others } => {
                let others = (others.iter()).map(ToString::to_string).collect::<Vec<_>>();
                anyhow::bail!(
                    "spaces you cannot control hold worktree {worktree}: {}; they release it themselves",
                    others.join(", ")
                )
            }
        }
    }

    /// Refuse `caller`, saying `message`, unless it controls one of the
    /// spaces `ids`: as one its command may ask to take for the first it
    /// could ask for, where its permissions propose.
    pub async fn ensure_controls_one(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        ids: &[SpaceId],
        message: String,
    ) -> Result<()> {
        let mut asking = None;
        for id in ids {
            match self.answer(daemon, caller, id, Question::Control).await? {
                Answer::Yes => return Ok(()),
                Answer::Ask(_) if asking.is_none() => asking = Some(id),
                Answer::Ask(_) | Answer::No => {}
            }
        }
        match asking {
            Some(id) => Err(OutsideReach::asking(Question::Control, id.clone(), &message).into()),
            None => Err(anyhow::Error::msg(message)),
        }
    }

    /// Refuse `caller` giving the space `to` an `access` to `worktree`,
    /// holding it when `hold`, saying `message`, unless it controls that
    /// space and has what it gives: as one its command may ask to take
    /// where its permissions propose.
    pub async fn ensure_gives_access(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        worktree: &WorktreeId,
        (to, access, hold): (&SpaceId, Access, bool),
        message: String,
    ) -> Result<()> {
        let accessed = self.accessed_worktree(daemon, caller, worktree).await?;
        let giving = Giving {
            to: to.clone(),
            placement: self.placement(daemon, caller, to).await?,
            access,
            hold,
        };
        let stances = self.stances(daemon, caller).await?;
        enforced(stances.gives_access(&accessed, &giving), message)
    }

    /// `worktree`, with where each space with access to it lies for
    /// `caller` and what its command's approvals take of the worktree.
    pub async fn accessed_worktree(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        worktree: &WorktreeId,
    ) -> Result<AccessedWorktree> {
        let mut accessors = Vec::new();
        for access in daemon.spaces().worktree_accesses(worktree).await? {
            let placement = self.placement(daemon, caller, &access.space).await?;
            accessors.push(access.at(placement));
        }
        Ok(AccessedWorktree {
            id: worktree.clone(),
            accessors,
            granted: Placement::of_worktree(caller.granted.as_ref(), worktree),
        })
    }

    /// Where the space `id` lies for `caller`, in this machine's tree and
    /// through the spaces above it on other machines.
    async fn placement(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
    ) -> Result<Placement> {
        let here = self.placement_here(caller, id).await?;
        Ok(here.or(self.placement_elsewhere(daemon, caller, id).await))
    }

    /// Where the space `id` lies for `caller` in this machine's tree.
    async fn placement_here(&self, caller: &Caller, id: &SpaceId) -> Result<Placement> {
        let mut placement = Placement {
            own_subtree: self.within_subtree(&caller.space_id, id).await?,
            ..Placement::default()
        };
        for question in Question::ALL {
            for granted in caller.granted_spaces(question) {
                if self.within_subtree(granted, id).await? {
                    match question {
                        Question::Read => placement.read_granted = true,
                        Question::Control => placement.control_granted = true,
                    }
                }
            }
        }
        Ok(placement)
    }

    /// Where the space `id` lies for `caller` through the spaces above it on
    /// other machines.
    async fn placement_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
    ) -> Placement {
        let ancestors = daemon.hub().ancestors_elsewhere(id).await;
        Placement {
            own_subtree: ancestors.contains(&caller.space_id),
            ..Placement::granted(caller.granted.as_ref(), |spaces| {
                spaces.iter().any(|granted| ancestors.contains(granted))
            })
        }
    }

    /// Whether `caller` answers yes to `question` for the space `id`.
    pub async fn reaches(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        question: Question,
    ) -> Result<bool> {
        Ok(self.answer(daemon, caller, id, question).await? == Answer::Yes)
    }

    /// Refuse `caller` the space `selector` names unless it answers yes to
    /// `question` for it, before it asks approval for an action there; none
    /// names no space.
    pub async fn ensure_selected_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: Option<&mut SpaceSelector>,
        question: Question,
    ) -> Result<()> {
        match selector {
            Some(selector) => {
                let space = daemon.spaces().space(selector).await?;
                self.ensure_reaches(daemon, caller, &space, question).await
            }
            None => Ok(()),
        }
    }

    /// Refuse `caller` the `space` it does not answer yes to `question` for.
    pub async fn ensure_reaches(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Space,
        question: Question,
    ) -> Result<()> {
        let message = unreached(&space.label());
        self.ensure_reaches_named(daemon, caller, &space.id, message, question)
            .await
    }

    /// Refuse `caller` what needs the space `id`, saying `message`, unless
    /// it answers yes to `question` for it: as one its command may ask to
    /// take where its permission for the question proposes.
    pub async fn ensure_reaches_named(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        message: String,
        question: Question,
    ) -> Result<()> {
        match self.answer(daemon, caller, id, question).await? {
            Answer::Yes => Ok(()),
            refused => Err(self
                .refusal_of(daemon, caller, refused, question, id, message)
                .await?),
        }
    }

    /// The refusal, saying `message`, of what needs the space `id`, for
    /// which `caller` does not answer yes to `question`: one its command
    /// may ask to take, naming the space by ID, where its permission for
    /// the question is `propose`, else one that names who coordinates a
    /// space it reads but may not control.
    pub async fn outside_scope(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        message: String,
        question: Question,
    ) -> Result<anyhow::Error> {
        let answer = self.answer(daemon, caller, id, question).await?;
        self.refusal_of(daemon, caller, answer, question, id, message)
            .await
    }

    /// The refusal `answer` gives to `question` for the space `id`, saying
    /// `message`, which names the coordinator of a space `caller` reads
    /// but may not control.
    async fn refusal_of(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        answer: Answer,
        question: Question,
        id: &SpaceId,
        message: String,
    ) -> Result<anyhow::Error> {
        let names_coordinator = answer == Answer::No
            && question == Question::Control
            && self.reaches(daemon, caller, id, Question::Read).await?;
        Ok(match names_coordinator {
            true => anyhow::Error::msg(self.naming_coordinator(daemon, id, message).await),
            false => refusal(answer, question, id, message),
        })
    }

    /// `message`, naming who coordinates the space `id`, the party that
    /// takes what the daemon reports of it, or `message` alone where that
    /// party cannot be read.
    async fn naming_coordinator(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        message: String,
    ) -> String {
        match self.coordinator_of(daemon, id, Source::Daemon).await {
            Ok(coordinator) => coordinating(message, coordinator.as_ref()),
            Err(error) => {
                crate::log!("the coordinator of space {id} goes unnamed: {error:#}");
                message
            }
        }
    }
}

/// What `decision` lets a request do: go on, or be refused saying
/// `message`, as one its command may ask to take for what the decision asks.
fn enforced(decision: Decision, message: String) -> Result<()> {
    match decision {
        Decision::Yes => Ok(()),
        Decision::Ask(asking) => Err(OutsideReach::asked(asking, &message).into()),
        Decision::No => Err(anyhow::Error::msg(message)),
    }
}

/// `message`, which refuses control of a space the caller reads, naming
/// the space's `coordinator`, none for the user, whom to ask instead.
fn coordinating(message: String, coordinator: Option<&ThreadSpace>) -> String {
    match coordinator {
        Some(coordinator) => format!("{message}; space {} coordinates it", coordinator.label()),
        None => format!("{message}; the user coordinates it"),
    }
}

/// The refusal `answer` gives to `question` for the space `id`, saying
/// `message`, without naming a coordinator.
fn refusal(answer: Answer, question: Question, id: &SpaceId, message: String) -> anyhow::Error {
    match answer {
        Answer::Ask(_) => OutsideReach::asking(question, id.clone(), &message).into(),
        Answer::Yes | Answer::No => anyhow::Error::msg(message),
    }
}

/// That the worktree of the space `named` is outside the caller's scope.
pub fn unreached_worktree(named: &impl std::fmt::Display) -> String {
    format!("the worktree of space {named} is outside this space's scope")
}

/// That the space a request names `named` is outside the caller's scope.
pub fn unreached(named: &impl std::fmt::Display) -> String {
    Reason::Outside.message(named)
}

#[cfg(test)]
mod tests;
