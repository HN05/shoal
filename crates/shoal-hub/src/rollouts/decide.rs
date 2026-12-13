use std::{collections::BTreeMap, time::Duration};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;

use super::record::{End, HubRollout};
use crate::time::UnixTime;

pub(crate) const STAGE_LIMIT: Duration = Duration::from_secs(30 * 60);

/// How long the record waits, once the hub runs the release, for the
/// machines that follow to run it too: as long as the hub refuses a
/// machine that follows before it alerts the user.
pub(crate) const SWITCH_LIMIT: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decision {
    pub record: Change,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Keep,
    Put(HubRollout),
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    StageOwn {
        version: String,
    },
    Notify {
        members: Vec<MemberId>,
    },
    Cancel {
        members: Vec<MemberId>,
        version: String,
    },
    TellCancelled {
        version: String,
        member: MemberId,
        stage: Stage,
    },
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

#[derive(Debug, Clone, Copy)]
pub(crate) struct Request<'a> {
    pub target: &'a str,
    pub running: &'a str,
    pub hub: &'a MemberId,
    pub now: UnixTime,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Staging {
    Staged { schema: i64 },
    Not(Stage),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment<'a> {
    pub hub: &'a MemberId,
    pub connected: &'a [MemberId],
    pub now: UnixTime,
}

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

fn followed(rollout: HubRollout) -> Decision {
    match rollout.end {
        Some(End::Switched { .. }) if rollout.waits_for().next().is_none() => Decision {
            record: Change::Delete,
            steps: Vec::new(),
        },
        _ => put(rollout, Vec::new()),
    }
}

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

/// The machines that have yet to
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

fn ends(rollout: &HubRollout, moment: Moment<'_>) -> bool {
    let staged = rollout.machines.get(moment.hub) == Some(&Stage::Staged);
    let reported = (moment.connected.iter())
        .all(|member| rollout.machines.get(member).is_some_and(Stage::reported));
    let late = moment.now >= rollout.started_at + STAGE_LIMIT;
    staged && (reported || late)
}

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

    fn stages(&self, version: &str) -> bool {
        self.end.is_none() && self.target == version
    }

    fn holds_notices(&self) -> bool {
        matches!(self.end, None | Some(End::Switch))
    }

    fn switched(&self) -> bool {
        matches!(self.end, Some(End::Switch | End::Switched { .. }))
    }

    pub(crate) fn ticks(&self) -> bool {
        matches!(self.end, None | Some(End::Switched { .. }))
    }

    fn waits_for(&self) -> impl Iterator<Item = &MemberId> {
        (self.machines.iter())
            .filter(|(member, stage)| {
                **member != self.hub && !matches!(stage, Stage::WontFollow { .. } | Stage::Runs)
            })
            .map(|(member, _)| member)
    }

    fn notified(&self, hub: &MemberId) -> Vec<MemberId> {
        (self.machines.keys())
            .filter(|member| *member != hub)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests;
