use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_daemon_base::callers::reach::worktrees::{
    AccessedWorktree, Decision, Giving, Removal as WorktreeRemoval,
};
use shoal_daemon_base::callers::reach::{
    Answer, Need, Placement, Question, Reason, Stances, Target, Verdict, denied_by,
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

    /// A config change may revoke an approval's actions while its command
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

    /// A caller's own space on another machine, which vouches for it, is its
    /// own.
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
            WorktreeRemoval::Refused {
                others,
                denied_by: key,
            } => {
                let others = (others.iter()).map(ToString::to_string).collect::<Vec<_>>();
                let held = format!(
                    "spaces you cannot control hold worktree {worktree}: {}",
                    others.join(", ")
                );
                anyhow::bail!("{}; they release it themselves", denied_by(key, &held))
            }
        }
    }

    pub async fn ensure_controls_one(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        ids: &[SpaceId],
        message: String,
    ) -> Result<()> {
        let (mut asking, mut denied) = (None, None);
        for id in ids {
            match self.answer(daemon, caller, id, Question::Control).await? {
                Answer::Yes => return Ok(()),
                Answer::Ask(_) if asking.is_none() => asking = Some(id),
                Answer::Ask(_) => {}
                Answer::No(key) => denied = Some(key),
            }
        }
        match (asking, denied) {
            (Some(id), _) => {
                Err(OutsideReach::asking(Question::Control, id.clone(), &message).into())
            }
            (None, Some(key)) => Err(anyhow::Error::msg(denied_by(key, &message))),
            (None, None) => Err(anyhow::Error::msg(message)),
        }
    }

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

    async fn placement(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
    ) -> Result<Placement> {
        let here = self.placement_here(caller, id).await?;
        Ok(here.or(self.placement_elsewhere(daemon, caller, id).await))
    }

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

    async fn placement_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
    ) -> Placement {
        let ancestors = match daemon.hub().ancestors_elsewhere(id).await {
            Ok(ancestors) => ancestors,
            Err(error) => {
                crate::log!("hub: could not read the spaces above {id}: {error:#}");
                Vec::new()
            }
        };
        Placement {
            own_subtree: ancestors.contains(&caller.space_id),
            ..Placement::granted(caller.granted.as_ref(), |spaces| {
                spaces.iter().any(|granted| ancestors.contains(granted))
            })
        }
    }

    pub async fn reaches(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        question: Question,
    ) -> Result<bool> {
        Ok(self.answer(daemon, caller, id, question).await? == Answer::Yes)
    }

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

    async fn refusal_of(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        answer: Answer,
        question: Question,
        id: &SpaceId,
        message: String,
    ) -> Result<anyhow::Error> {
        let message = match answer {
            Answer::No(key) => denied_by(key, &message),
            Answer::Yes | Answer::Ask(_) => message,
        };
        let names_coordinator = matches!(answer, Answer::No(_))
            && question == Question::Control
            && self.reaches(daemon, caller, id, Question::Read).await?;
        Ok(match names_coordinator {
            true => anyhow::Error::msg(self.naming_coordinator(daemon, id, message).await),
            false => refusal(answer, question, id, message),
        })
    }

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

fn enforced(decision: Decision, message: String) -> Result<()> {
    match decision {
        Decision::Yes => Ok(()),
        Decision::Ask(asking) => Err(OutsideReach::asked(asking, &message).into()),
        Decision::No(key) => Err(anyhow::Error::msg(denied_by(key, &message))),
    }
}

fn coordinating(message: String, coordinator: Option<&ThreadSpace>) -> String {
    match coordinator {
        Some(coordinator) => format!("{message}; space {} coordinates it", coordinator.label()),
        None => format!("{message}; the user coordinates it"),
    }
}

fn refusal(answer: Answer, question: Question, id: &SpaceId, message: String) -> anyhow::Error {
    match answer {
        Answer::Ask(_) => OutsideReach::asking(question, id.clone(), &message).into(),
        Answer::Yes | Answer::No(_) => anyhow::Error::msg(message),
    }
}

pub fn unreached_worktree(named: &impl std::fmt::Display) -> String {
    format!("the worktree of space {named} is outside this space's scope")
}

pub fn unreached(named: &impl std::fmt::Display) -> String {
    Reason::Outside.message(named)
}

#[cfg(test)]
mod tests;
