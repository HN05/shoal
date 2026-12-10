//! The hub's decisions over its rollout, as pure functions of the record
//! and the event, which return the record to keep and the steps to run
//! after it commits.
use std::{collections::BTreeMap, time::Duration};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;

use super::record::{End, HubRollout};
use crate::time::UnixTime;

/// How long the stage waits for the machines that follow before the hub
/// switches without those that have not reported.
pub(crate) const STAGE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// How long the record waits, once the hub runs the release, for the
/// machines that follow to run it too: as long as the hub refuses a
/// machine that follows before it alerts the user.
pub(crate) const SWITCH_LIMIT: Duration = Duration::from_secs(30 * 60);

/// What a decision changes, and the steps that run once it commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decision {
    pub record: Change,
    pub steps: Vec<Step>,
}

/// What a decision does to the rollout's record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Keep,
    Put(HubRollout),
    Delete,
}

/// What runs once a decision commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    /// The hub stages `version` for itself.
    StageOwn { version: String },
    /// The hub sends each of `members` the notice of the rollout's stage.
    Notify { members: Vec<MemberId> },
    /// The hub tells each of `members` that the stage of `version` ended
    /// without a switch.
    Cancel {
        members: Vec<MemberId>,
        version: String,
    },
    /// The hub tells the user that `member`'s `stage` stopped the rollout
    /// to `version`.
    TellCancelled {
        version: String,
        member: MemberId,
        stage: Stage,
    },
    /// The hub switches to the release it staged.
    Switch,
}

impl Decision {
    fn keep() -> Self {
        Self {
            record: Change::Keep,
            steps: Vec::new(),
        }
    }
}

/// A request to roll `target` out, which the hub that runs `running` and
/// is the machine `hub` received at `now`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Request<'a> {
    pub target: &'a str,
    pub running: &'a str,
    pub hub: &'a MemberId,
    pub now: UnixTime,
}

/// Decide a request for a rollout while `current` is recorded. A request
/// for the release the hub runs ends a stage under way, and one for another
/// release replaces the rollout and stages again; either way the machines
/// the replaced rollout notified let its notice go. A request for the
/// release a stage or a switch under way rolls out joins it.
pub(crate) fn request(current: Option<&HubRollout>, request: Request<'_>) -> Decision {
    let joins = |rollout: &HubRollout| {
        rollout.target == request.target
            && rollout.end.as_ref().is_none_or(|end| *end == End::Switch)
    };
    match current {
        Some(rollout) if joins(rollout) => Decision::keep(),
        _ if request.target == request.running => match current {
            Some(rollout) if rollout.end.is_none() => Decision {
                record: Change::Delete,
                steps: vec![Step::Cancel {
                    members: rollout.notified(request.hub),
                    version: rollout.target.clone(),
                }],
            },
            _ => Decision::keep(),
        },
        _ => {
            let replaced = current.filter(|rollout| rollout.holds_notices());
            let cancel = replaced.map(|rollout| Step::Cancel {
                members: rollout.notified(request.hub),
                version: rollout.target.clone(),
            });
            let stage = Step::StageOwn {
                version: request.target.to_owned(),
            };
            Decision {
                record: Change::Put(HubRollout::new(request.target, request.hub, request.now)),
                steps: cancel.into_iter().chain([stage]).collect(),
            }
        }
    }
}

/// Decide the rollout once the hub's daemon started on `running` at
/// `now`: follow the machines of one it switched to, forget another whose
/// release it runs, stage again one whose stage ran, and switch again to
/// one whose switch the restart cut off.
pub(crate) fn resumed(current: Option<&HubRollout>, running: &str, now: UnixTime) -> Decision {
    match current {
        Some(rollout) if rollout.target == running && rollout.switched() => {
            let mut rollout = rollout.clone();
            if rollout.end == Some(End::Switch) {
                rollout.end = Some(End::Switched { at: now });
            }
            rollout.machines.insert(rollout.hub.clone(), Stage::Runs);
            followed(rollout)
        }
        Some(rollout) if rollout.target == running => Decision {
            record: Change::Delete,
            steps: Vec::new(),
        },
        Some(rollout) if rollout.end.is_none() => Decision {
            record: Change::Keep,
            steps: vec![Step::StageOwn {
                version: rollout.target.clone(),
            }],
        },
        Some(rollout) if rollout.end == Some(End::Switch) => Decision {
            record: Change::Keep,
            steps: vec![Step::Switch],
        },
        _ => Decision::keep(),
    }
}

/// Decide that the hub's switch to `version` failed with `error`: the
/// rollout ends without it, so a later request stages the release again.
pub(crate) fn switch_failed(
    current: Option<&HubRollout>,
    version: &str,
    error: String,
) -> Decision {
    let Some(rollout) =
        current.filter(|rollout| rollout.target == version && rollout.end == Some(End::Switch))
    else {
        return Decision::keep();
    };
    let mut rollout = rollout.clone();
    let stage = Stage::Failed { error };
    let hub = rollout.hub.clone();
    rollout.machines.insert(hub.clone(), stage.clone());
    rollout.end = None;
    cancel(rollout, &hub, stage)
}

/// The machines to tell to switch to `installed`, the release the hub
/// installed and restarts onto: each of `connected` that staged the
/// release of the rollout `current` switches to.
pub(crate) fn switching(
    current: Option<&HubRollout>,
    installed: &str,
    connected: &[MemberId],
) -> Vec<MemberId> {
    let Some(rollout) =
        current.filter(|rollout| rollout.target == installed && rollout.end == Some(End::Switch))
    else {
        return Vec::new();
    };
    (connected.iter())
        .filter(|member| rollout.machines.get(*member) == Some(&Stage::Staged))
        .cloned()
        .collect()
}

/// What a machine's stage of a release found: the version of the state the
/// release writes, or the stage that keeps the machine from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Staging {
    Staged { schema: i64 },
    Not(Stage),
}

/// The machines and time a decision reads besides the record: the
/// machines whose links are open, apart from the hub's own, and now.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment<'a> {
    pub hub: &'a MemberId,
    pub connected: &'a [MemberId],
    pub now: UnixTime,
}

/// Decide the hub's own stage of `version`, which keeps state at version
/// `state`. Once staged, the hub notifies each connected machine.
pub(crate) fn own_staged(
    current: Option<&HubRollout>,
    (version, own): (&str, Staging),
    state: i64,
    moment: Moment<'_>,
) -> Decision {
    let Some(rollout) = current.filter(|rollout| rollout.stages(version)) else {
        return Decision::keep();
    };
    let mut rollout = rollout.clone();
    let stage = match own {
        Staging::Staged { schema } if schema < state => Stage::CantRead { state },
        Staging::Staged { schema } => {
            rollout.schema = Some(schema);
            Stage::Staged
        }
        Staging::Not(stage) => stage,
    };
    rollout.machines.insert(moment.hub.clone(), stage.clone());
    match stage {
        Stage::Staged => {
            for member in moment.connected {
                rollout.machines.insert(member.clone(), Stage::Staging);
            }
            let notify = Step::Notify {
                members: moment.connected.to_vec(),
            };
            ended(rollout, moment, vec![notify])
        }
        Stage::Staging | Stage::Upgrade | Stage::Runs => put(rollout, Vec::new()),
        Stage::Failed { .. } | Stage::WontFollow { .. } | Stage::CantRead { .. } => {
            cancel(rollout, moment.hub, stage)
        }
    }
}

/// Decide `member`'s link opening to the hub that runs `running`: while
/// the stage runs and the hub has staged, the machine hears of it. Once
/// the hub runs the release it switched to, a machine the rollout counts
/// runs it too.
pub(crate) fn connected(
    current: Option<&HubRollout>,
    member: &MemberId,
    running: &str,
) -> Decision {
    match current {
        Some(rollout) if rollout.end.is_none() && rollout.schema.is_some() => {
            let mut rollout = rollout.clone();
            rollout.machines.insert(member.clone(), Stage::Staging);
            put(
                rollout,
                vec![Step::Notify {
                    members: vec![member.clone()],
                }],
            )
        }
        Some(rollout)
            if rollout.target == running
                && rollout.switched()
                && rollout.machines.contains_key(member) =>
        {
            let mut rollout = rollout.clone();
            rollout.machines.insert(member.clone(), Stage::Runs);
            followed(rollout)
        }
        _ => Decision::keep(),
    }
}

/// Keep `rollout`, which the hub switched to, until every machine it
/// waits for runs its release.
fn followed(rollout: HubRollout) -> Decision {
    match rollout.end {
        Some(End::Switched { .. }) if rollout.waits_for().next().is_none() => Decision {
            record: Change::Delete,
            steps: Vec::new(),
        },
        _ => put(rollout, Vec::new()),
    }
}

/// Decide `member`'s report of `stage` for the rollout to `version`. A
/// report of another release, or of a machine the hub never notified, is
/// stale. A machine that cannot read the release's state cancels it.
pub(crate) fn reported(
    current: Option<&HubRollout>,
    (member, version, stage): (&MemberId, &str, Stage),
    moment: Moment<'_>,
) -> Decision {
    let Some(rollout) = current.filter(|rollout| {
        rollout.stages(version)
            && member != moment.hub
            && rollout.machines.contains_key(member)
            && stage != Stage::Runs
    }) else {
        return Decision::keep();
    };
    let mut rollout = rollout.clone();
    rollout.machines.insert(member.clone(), stage.clone());
    match stage {
        Stage::CantRead { .. } => cancel(rollout, member, stage),
        _ => ended(rollout, moment, Vec::new()),
    }
}

/// Decide whether the stage ends at `moment`, or the record, once the hub
/// has run the release for [`SWITCH_LIMIT`]. The machines that have yet to
/// run it follow once the hub refuses them.
pub(crate) fn tick(current: Option<&HubRollout>, moment: Moment<'_>) -> Decision {
    match current {
        Some(rollout) if rollout.end.is_none() => match ends(rollout, moment) {
            true => switch(rollout.clone(), Vec::new()),
            false => Decision::keep(),
        },
        Some(HubRollout {
            end: Some(End::Switched { at }),
            ..
        }) if moment.now >= *at + SWITCH_LIMIT => Decision {
            record: Change::Delete,
            steps: Vec::new(),
        },
        _ => Decision::keep(),
    }
}

/// Whether the stage of `rollout` ends at `moment`: once the hub staged,
/// and each connected machine reported or the stage ran out of time.
fn ends(rollout: &HubRollout, moment: Moment<'_>) -> bool {
    let staged = rollout.machines.get(moment.hub) == Some(&Stage::Staged);
    let reported = (moment.connected.iter())
        .all(|member| rollout.machines.get(member).is_some_and(Stage::reported));
    let late = moment.now >= rollout.started_at + STAGE_LIMIT;
    staged && (reported || late)
}

/// Keep `rollout`, switched when its stage ends at `moment`, with `steps`
/// before.
fn ended(rollout: HubRollout, moment: Moment<'_>, steps: Vec<Step>) -> Decision {
    match ends(&rollout, moment) {
        true => switch(rollout, steps),
        false => put(rollout, steps),
    }
}

fn switch(mut rollout: HubRollout, mut steps: Vec<Step>) -> Decision {
    rollout.end = Some(End::Switch);
    steps.push(Step::Switch);
    put(rollout, steps)
}

/// End `rollout` without a switch, since `member`'s `stage` keeps it from
/// the release.
fn cancel(mut rollout: HubRollout, member: &MemberId, stage: Stage) -> Decision {
    rollout.end = Some(End::Cancelled {
        member: member.clone(),
        stage: stage.clone(),
    });
    let hub = rollout.hub.clone();
    let steps = vec![
        Step::Cancel {
            members: rollout.notified(&hub),
            version: rollout.target.clone(),
        },
        Step::TellCancelled {
            version: rollout.target.clone(),
            member: member.clone(),
            stage,
        },
    ];
    put(rollout, steps)
}

fn put(rollout: HubRollout, steps: Vec<Step>) -> Decision {
    Decision {
        record: Change::Put(rollout),
        steps,
    }
}

impl HubRollout {
    /// A rollout to `target` that the hub, the machine `hub`, starts at
    /// `now` by staging it for itself.
    pub(crate) fn new(target: &str, hub: &MemberId, now: UnixTime) -> Self {
        Self {
            target: target.to_owned(),
            schema: None,
            started_at: now,
            hub: hub.clone(),
            machines: BTreeMap::from([(hub.clone(), Stage::Staging)]),
            end: None,
        }
    }

    /// Whether its stage of `version` runs.
    fn stages(&self, version: &str) -> bool {
        self.end.is_none() && self.target == version
    }

    /// Whether the machines it notified still hold its notice: until a
    /// cancellation let it go, or the hub's restart onto its release ended
    /// their links.
    fn holds_notices(&self) -> bool {
        matches!(self.end, None | Some(End::Switch))
    }

    /// Whether its stage ended in a switch.
    fn switched(&self) -> bool {
        matches!(self.end, Some(End::Switch | End::Switched { .. }))
    }

    /// Whether time can end it, or its stage: while the stage runs, and
    /// while the hub runs its release and waits for its machines.
    pub(crate) fn ticks(&self) -> bool {
        matches!(self.end, None | Some(End::Switched { .. }))
    }

    /// The machines it waits for once the hub switched: each it counts that
    /// follows, the hub's own aside, that it has not seen run the release.
    fn waits_for(&self) -> impl Iterator<Item = &MemberId> {
        (self.machines.iter())
            .filter(|(member, stage)| {
                **member != self.hub && !matches!(stage, Stage::WontFollow { .. } | Stage::Runs)
            })
            .map(|(member, _)| member)
    }

    /// The machines it notified, all but the hub's own.
    fn notified(&self, hub: &MemberId) -> Vec<MemberId> {
        (self.machines.keys())
            .filter(|member| *member != hub)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests;
