use super::*;
use crate::stops::HandoverHold;
use shoal_protocol::test_support::workspace;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
struct Decisions {
    cause: EventCause,
    ends_space: bool,
    converts: bool,
    keeps_branch: bool,
    unattended: bool,
    waits_for_grace: bool,
    refuses_holds: bool,
    skips_stalled: bool,
    discards_archived_files: bool,
    announces_children: bool,
    ends_announced: bool,
    inspection: InspectionPolicy,
    stop_policy: StopPolicy,
    keeps_agents_place: bool,
    worktree_ties: WorktreeTies,
    refuses_unsaved_files: bool,
    refuses_unpushed_commits: bool,
    moved: bool,
    carried_through: bool,
    elsewhere: Option<Elsewhere>,
    child_cause: EventCause,
    handovers: HandoverHold,
    child_handovers: HandoverHold,
}

#[derive(Clone, Debug, PartialEq)]
struct Elsewhere {
    confirmed: Option<Vec<SpaceId>>,
    cause: EventCause,
}

fn decide(removal: Removal<'_>) -> Decisions {
    Decisions {
        cause: removal.cause(),
        ends_space: removal.ends_space(),
        converts: removal.converts(),
        keeps_branch: removal.keeps_branch(),
        unattended: removal.unattended(),
        waits_for_grace: removal.waits_for_grace(),
        refuses_holds: removal.refuses_holds(),
        skips_stalled: removal.skips_stalled(),
        discards_archived_files: removal.discards_archived_files(),
        announces_children: removal.announces_children(),
        ends_announced: removal.ends_announced(),
        inspection: removal.inspection(),
        stop_policy: removal.stop_policy(),
        keeps_agents_place: removal.keeps_agents_place(),
        worktree_ties: removal.worktree_ties(),
        refuses_unsaved_files: refuses(removal, unsaved_files()),
        refuses_unpushed_commits: refuses(removal, unpushed_commits()),
        moved: removal.moved().is_some(),
        carried_through: removal.carried_through(),
        elsewhere: removal.below_elsewhere().map(|below| Elsewhere {
            confirmed: below.confirmed.map(<[SpaceId]>::to_vec),
            cause: below.cause,
        }),
        child_cause: removal.of_child().cause(),
        handovers: removal.handover_hold(),
        child_handovers: removal.of_child().handover_hold(),
    }
}

fn refuses(removal: Removal<'_>, check: RemovalCheck) -> bool {
    removal.verify(&check, Stage::Initial).is_err()
}

fn unsaved_files() -> RemovalCheck {
    RemovalCheck {
        dirty: true,
        matches_default_branch: true,
        ..clean()
    }
}

fn unpushed_commits() -> RemovalCheck {
    RemovalCheck {
        unpushed_commits: 2,
        ..clean()
    }
}

fn clean() -> RemovalCheck {
    RemovalCheck {
        workspace: workspace("w", "repo", "fix", Path::new("/w")),
        running_commands: 0,
        processes: vec![],
        dirty: false,
        starting_files: false,
        changed_files: vec![],
        changed_files_omitted: 0,
        unsaved_files_archived: false,
        disowned: false,
        unpushed_commits: 0,
        branch: Some("fix".into()),
        head: None,
        matches_default_branch: false,
        integrated: false,
        starting_commits: false,
    }
}

struct Samples {
    seen: Vec<SpaceId>,
    narrowed: Vec<SpaceId>,
    consent: UnsavedWork,
    moved: BTreeMap<SpaceId, CheckpointNumber>,
    ancestor: CompletedAncestor,
    mode: crate::config::modes::ModeName,
}

impl Samples {
    fn new() -> Self {
        let seen = vec![SpaceId::from("seen")];
        Self {
            narrowed: vec![SpaceId::from("narrowed")],
            consent: UnsavedWork::Confirmed {
                files: true,
                detached_head: None,
                files_restorable: false,
                children: Some(seen.clone()),
            },
            seen,
            moved: BTreeMap::from([(SpaceId::from("w"), CheckpointNumber::from(3))]),
            ancestor: CompletedAncestor {
                id: SpaceId::from("above"),
                name: "above".into(),
            },
            mode: crate::model::chat_mode(),
        }
    }

    fn automatic(rule: Rule, cause: EventCause) -> Removal<'static> {
        Removal::Automatic {
            snapshot: Snapshot {
                rule,
                signals: 0,
                tree: 0,
            },
            cause,
        }
    }

    fn within_handovers(removal: Removal<'static>) -> Removal<'static> {
        match removal {
            Removal::Parent {
                cause,
                refuse_holds,
                confirmed,
                moved,
                lives_on,
                announced,
                deletes_all_unsaved,
                ..
            } => Removal::Parent {
                cause,
                refuse_holds,
                confirmed,
                moved,
                lives_on,
                handovers: HandoverHold::Held,
                announced,
                deletes_all_unsaved,
            },
            removal => removal,
        }
    }

    fn parent(cause: EventCause) -> Removal<'static> {
        Removal::Parent {
            cause,
            refuse_holds: false,
            confirmed: None,
            moved: None,
            lives_on: false,
            handovers: HandoverHold::Free,
            announced: !matches!(cause, EventCause::Manual | EventCause::Repository),
            deletes_all_unsaved: false,
        }
    }
}

/// The match names every kind, so a new kind fails to compile until it has a
/// place, and the table test fails until the table has a row of it.
fn kind(removal: Removal<'_>) -> usize {
    match removal {
        Removal::Merged { .. } => 0,
        Removal::Completed { .. } => 1,
        Removal::Manual { .. } => 2,
        Removal::Automatic { .. } => 3,
        Removal::Deleted => 4,
        Removal::UnderCompleted { .. } => 5,
        Removal::Parent { .. } => 6,
        Removal::Converted { .. } => 7,
        Removal::ForAll => 8,
        Removal::Retried { .. } => 9,
    }
}

const KINDS: usize = 10;

fn table(samples: &Samples) -> Vec<(&'static str, Removal<'_>, Decisions)> {
    let merged = Decisions {
        cause: EventCause::Pr,
        ends_space: true,
        converts: false,
        keeps_branch: false,
        unattended: true,
        waits_for_grace: true,
        refuses_holds: false,
        skips_stalled: true,
        discards_archived_files: false,
        announces_children: true,
        ends_announced: true,
        inspection: InspectionPolicy::IncludeDirectoryProcesses,
        stop_policy: StopPolicy::ForRemoval,
        keeps_agents_place: false,
        worktree_ties: WorktreeTies::All,
        refuses_unsaved_files: true,
        refuses_unpushed_commits: false,
        moved: false,
        carried_through: true,
        elsewhere: Some(Elsewhere {
            confirmed: None,
            cause: EventCause::Pr,
        }),
        child_cause: EventCause::Parent,
        handovers: HandoverHold::Free,
        child_handovers: HandoverHold::Free,
    };
    let completed = Decisions {
        cause: EventCause::Completion,
        refuses_unpushed_commits: true,
        elsewhere: Some(Elsewhere {
            confirmed: None,
            cause: EventCause::Completion,
        }),
        ..merged.clone()
    };
    let manual = Decisions {
        cause: EventCause::Manual,
        ends_space: true,
        converts: false,
        keeps_branch: false,
        unattended: false,
        waits_for_grace: false,
        refuses_holds: false,
        skips_stalled: false,
        discards_archived_files: false,
        announces_children: false,
        ends_announced: false,
        inspection: InspectionPolicy::IncludeDirectoryProcesses,
        stop_policy: StopPolicy::ForRemoval,
        keeps_agents_place: false,
        worktree_ties: WorktreeTies::All,
        refuses_unsaved_files: true,
        refuses_unpushed_commits: false,
        moved: false,
        carried_through: true,
        elsewhere: Some(Elsewhere {
            confirmed: None,
            cause: EventCause::Manual,
        }),
        child_cause: EventCause::Parent,
        handovers: HandoverHold::Free,
        child_handovers: HandoverHold::Free,
    };
    let idle = Decisions {
        cause: EventCause::Idle,
        ends_space: true,
        converts: false,
        keeps_branch: false,
        unattended: true,
        waits_for_grace: true,
        refuses_holds: false,
        skips_stalled: true,
        discards_archived_files: false,
        announces_children: true,
        ends_announced: true,
        inspection: InspectionPolicy::IncludeDirectoryProcesses,
        stop_policy: StopPolicy::RequireCompleteProof,
        keeps_agents_place: false,
        worktree_ties: WorktreeTies::Programs,
        refuses_unsaved_files: true,
        refuses_unpushed_commits: true,
        moved: false,
        carried_through: true,
        elsewhere: Some(Elsewhere {
            confirmed: None,
            cause: EventCause::Idle,
        }),
        child_cause: EventCause::Parent,
        handovers: HandoverHold::Free,
        child_handovers: HandoverHold::Free,
    };
    let parent = Decisions {
        cause: EventCause::Parent,
        ends_space: true,
        converts: false,
        keeps_branch: false,
        unattended: false,
        waits_for_grace: false,
        refuses_holds: false,
        skips_stalled: false,
        discards_archived_files: true,
        announces_children: true,
        ends_announced: true,
        inspection: InspectionPolicy::GitOnly,
        stop_policy: StopPolicy::ForRemoval,
        keeps_agents_place: false,
        worktree_ties: WorktreeTies::All,
        refuses_unsaved_files: false,
        refuses_unpushed_commits: false,
        moved: false,
        carried_through: false,
        elsewhere: Some(Elsewhere {
            confirmed: None,
            cause: EventCause::Completion,
        }),
        child_cause: EventCause::Parent,
        handovers: HandoverHold::Free,
        child_handovers: HandoverHold::Free,
    };
    vec![
        ("merged", Removal::Merged { head: "abc" }, merged.clone()),
        (
            "completed",
            Removal::Completed {
                head: "abc",
                integrated: false,
                cause: EventCause::Completion,
            },
            completed.clone(),
        ),
        (
            "completed, its work integrated in another branch",
            Removal::Completed {
                head: "abc",
                integrated: true,
                cause: EventCause::Completion,
            },
            Decisions {
                refuses_unpushed_commits: false,
                ..completed.clone()
            },
        ),
        (
            "completed, marked done by hand",
            Removal::Completed {
                head: "abc",
                integrated: false,
                cause: EventCause::Manual,
            },
            Decisions {
                cause: EventCause::Manual,
                announces_children: false,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::Manual,
                }),
                ..completed.clone()
            },
        ),
        (
            "manual, by the user",
            Removal::Manual {
                unsaved: &NOTHING,
                inspection: InspectionPolicy::IncludeDirectoryProcesses,
                release_holds: true,
                taking: None,
                for_repository: false,
                moved: None,
                lives_on: false,
            },
            manual.clone(),
        ),
        (
            "manual, by a workspace process with consent",
            Removal::Manual {
                unsaved: &samples.consent,
                inspection: InspectionPolicy::GitOnly,
                release_holds: false,
                taking: None,
                for_repository: false,
                moved: None,
                lives_on: false,
            },
            Decisions {
                refuses_holds: true,
                inspection: InspectionPolicy::GitOnly,
                refuses_unsaved_files: false,
                elsewhere: Some(Elsewhere {
                    confirmed: Some(samples.seen.clone()),
                    cause: EventCause::Manual,
                }),
                ..manual.clone()
            },
        ),
        (
            "manual, narrowed, of a space that lives on elsewhere",
            Removal::Manual {
                unsaved: &samples.consent,
                inspection: InspectionPolicy::IncludeDirectoryProcesses,
                release_holds: true,
                taking: Some(&samples.narrowed),
                for_repository: false,
                moved: Some(&samples.moved),
                lives_on: true,
            },
            Decisions {
                ends_space: false,
                refuses_unsaved_files: false,
                moved: true,
                carried_through: false,
                elsewhere: Some(Elsewhere {
                    confirmed: Some(samples.narrowed.clone()),
                    cause: EventCause::Manual,
                }),
                ..manual.clone()
            },
        ),
        (
            "manual, with its repository",
            Removal::Manual {
                unsaved: &NOTHING,
                inspection: InspectionPolicy::IncludeDirectoryProcesses,
                release_holds: true,
                taking: None,
                for_repository: true,
                moved: None,
                lives_on: false,
            },
            Decisions {
                cause: EventCause::Repository,
                carried_through: false,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::Repository,
                }),
                child_cause: EventCause::Repository,
                handovers: HandoverHold::Held,
                child_handovers: HandoverHold::Held,
                ..manual.clone()
            },
        ),
        (
            "automatic, idle",
            Samples::automatic(Rule::Idle, EventCause::Idle),
            idle.clone(),
        ),
        (
            "automatic, merged",
            Samples::automatic(Rule::Merged, EventCause::Merged),
            Decisions {
                cause: EventCause::Merged,
                discards_archived_files: true,
                refuses_unsaved_files: false,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::Merged,
                }),
                ..idle.clone()
            },
        ),
        (
            "automatic, to free disk space",
            Samples::automatic(Rule::Idle, EventCause::DiskSpace),
            Decisions {
                cause: EventCause::DiskSpace,
                waits_for_grace: false,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::DiskSpace,
                }),
                ..idle.clone()
            },
        ),
        (
            "automatic, at the user's request",
            Samples::automatic(Rule::Idle, EventCause::Manual),
            Decisions {
                cause: EventCause::Manual,
                waits_for_grace: false,
                announces_children: false,
                ends_announced: false,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::Manual,
                }),
                ..idle.clone()
            },
        ),
        (
            "deleted",
            Removal::Deleted,
            Decisions {
                cause: EventCause::MissingDirectory,
                ends_space: true,
                converts: false,
                keeps_branch: false,
                unattended: false,
                waits_for_grace: false,
                refuses_holds: false,
                skips_stalled: true,
                discards_archived_files: false,
                announces_children: true,
                ends_announced: true,
                inspection: InspectionPolicy::IncludeDirectoryProcesses,
                stop_policy: StopPolicy::RequireCompleteProof,
                keeps_agents_place: false,
                worktree_ties: WorktreeTies::All,
                refuses_unsaved_files: false,
                refuses_unpushed_commits: false,
                moved: false,
                carried_through: false,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::MissingDirectory,
                }),
                child_cause: EventCause::Parent,
                handovers: HandoverHold::Free,
                child_handovers: HandoverHold::Free,
            },
        ),
        (
            "under a completed ancestor",
            Removal::UnderCompleted {
                ancestor: &samples.ancestor,
            },
            Decisions {
                cause: EventCause::ParentCompletion,
                ends_space: true,
                converts: false,
                keeps_branch: false,
                unattended: true,
                waits_for_grace: true,
                refuses_holds: false,
                skips_stalled: true,
                discards_archived_files: true,
                announces_children: true,
                ends_announced: true,
                inspection: InspectionPolicy::GitOnly,
                stop_policy: StopPolicy::ForRemoval,
                keeps_agents_place: false,
                worktree_ties: WorktreeTies::All,
                refuses_unsaved_files: false,
                refuses_unpushed_commits: false,
                moved: false,
                carried_through: true,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::ParentCompletion,
                }),
                child_cause: EventCause::Parent,
                handovers: HandoverHold::Free,
                child_handovers: HandoverHold::Free,
            },
        ),
        (
            "retried",
            Removal::Retried {
                cause: EventCause::Manual,
                unused_only: false,
                confirmed: Some(&samples.seen),
            },
            Decisions {
                cause: EventCause::Manual,
                skips_stalled: true,
                announces_children: false,
                ends_announced: false,
                carried_through: true,
                elsewhere: Some(Elsewhere {
                    confirmed: Some(samples.seen.clone()),
                    cause: EventCause::Manual,
                }),
                ..parent.clone()
            },
        ),
        (
            "retried, of automatic cleanup",
            Removal::Retried {
                cause: EventCause::Idle,
                unused_only: true,
                confirmed: None,
            },
            Decisions {
                cause: EventCause::Idle,
                skips_stalled: true,
                ends_announced: false,
                inspection: InspectionPolicy::IncludeDirectoryProcesses,
                worktree_ties: WorktreeTies::Programs,
                carried_through: true,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::Idle,
                }),
                ..parent.clone()
            },
        ),
        (
            "parent, unattended",
            Samples::parent(EventCause::Completion),
            parent.clone(),
        ),
        (
            "parent, of a workspace process's removal of a space that lives on",
            Removal::Parent {
                cause: EventCause::Manual,
                refuse_holds: true,
                confirmed: Some(&samples.seen),
                moved: Some(&samples.moved),
                lives_on: true,
                handovers: HandoverHold::Free,
                announced: false,
                deletes_all_unsaved: false,
            },
            Decisions {
                ends_space: false,
                refuses_holds: true,
                announces_children: false,
                ends_announced: false,
                moved: true,
                elsewhere: Some(Elsewhere {
                    confirmed: Some(samples.seen.clone()),
                    cause: EventCause::Manual,
                }),
                ..parent.clone()
            },
        ),
        (
            "parent, with its repository",
            Samples::within_handovers(Samples::parent(EventCause::Repository)),
            Decisions {
                cause: EventCause::Repository,
                announces_children: false,
                ends_announced: false,
                elsewhere: Some(Elsewhere {
                    confirmed: None,
                    cause: EventCause::Repository,
                }),
                child_cause: EventCause::Repository,
                handovers: HandoverHold::Held,
                child_handovers: HandoverHold::Held,
                ..parent.clone()
            },
        ),
        (
            "converted",
            Removal::Converted {
                to: ConvertedTo::Chat(crate::lifecycle::Chat {
                    mode: &samples.mode,
                    narrowing: Default::default(),
                    restart: None,
                }),
            },
            Decisions {
                cause: EventCause::Manual,
                ends_space: false,
                converts: true,
                keeps_branch: true,
                unattended: false,
                waits_for_grace: false,
                refuses_holds: true,
                skips_stalled: false,
                discards_archived_files: true,
                announces_children: false,
                ends_announced: false,
                inspection: InspectionPolicy::GitOnly,
                stop_policy: StopPolicy::ForRemoval,
                keeps_agents_place: true,
                worktree_ties: WorktreeTies::All,
                refuses_unsaved_files: false,
                refuses_unpushed_commits: false,
                moved: false,
                carried_through: false,
                elsewhere: None,
                child_cause: EventCause::Parent,
                handovers: HandoverHold::Held,
                child_handovers: HandoverHold::Held,
            },
        ),
        (
            "converted to its task",
            Removal::Converted {
                to: ConvertedTo::Task(crate::model::SpaceTask::CiJob),
            },
            Decisions {
                cause: EventCause::Manual,
                ends_space: false,
                converts: true,
                keeps_branch: true,
                unattended: false,
                waits_for_grace: false,
                refuses_holds: true,
                skips_stalled: false,
                discards_archived_files: true,
                announces_children: false,
                ends_announced: false,
                inspection: InspectionPolicy::GitOnly,
                stop_policy: StopPolicy::ForRemoval,
                keeps_agents_place: true,
                worktree_ties: WorktreeTies::All,
                refuses_unsaved_files: false,
                refuses_unpushed_commits: false,
                moved: false,
                carried_through: false,
                elsewhere: None,
                child_cause: EventCause::Parent,
                handovers: HandoverHold::Free,
                child_handovers: HandoverHold::Free,
            },
        ),
        (
            "for every space",
            Removal::ForAll,
            Decisions {
                cause: EventCause::Manual,
                ends_space: false,
                converts: false,
                keeps_branch: true,
                unattended: false,
                waits_for_grace: false,
                refuses_holds: true,
                skips_stalled: false,
                discards_archived_files: true,
                announces_children: false,
                ends_announced: false,
                inspection: InspectionPolicy::GitOnly,
                stop_policy: StopPolicy::ForRemoval,
                keeps_agents_place: false,
                worktree_ties: WorktreeTies::All,
                refuses_unsaved_files: false,
                refuses_unpushed_commits: false,
                moved: false,
                carried_through: false,
                elsewhere: None,
                child_cause: EventCause::Parent,
                handovers: HandoverHold::Free,
                child_handovers: HandoverHold::Free,
            },
        ),
    ]
}

#[test]
fn each_kind_of_removal_decides_as_its_row_says() {
    let samples = Samples::new();
    let mut covered = [false; KINDS];
    for (row, removal, expected) in table(&samples) {
        covered[kind(removal)] = true;
        assert_eq!(decide(removal), expected, "{row}");
    }
    assert_eq!(covered, [true; KINDS], "a kind of removal has no row");
}

#[test]
fn spaces_below_inherit_their_removals_holds_consent_move_and_announcement() {
    let samples = Samples::new();
    for (row, removal, _) in table(&samples) {
        let child = removal.of_child();
        assert_eq!(
            (
                child.refuses_holds(),
                child.confirmed_children(),
                child.moved(),
                child.lives_on(),
                child.ends_announced()
            ),
            (
                removal.refuses_holds(),
                removal.confirmed_children(),
                removal.moved(),
                removal.lives_on(),
                removal.ends_announced()
            ),
            "{row}"
        );
        if let Some(below) = removal.below_elsewhere() {
            assert_eq!(below.refuse_holds, removal.refuses_holds(), "{row}");
            assert_eq!(below.announced, removal.ends_announced(), "{row}");
        }
    }
}

#[test]
fn a_replica_goes_with_work_its_home_lacks_only_once_its_deletion_is_confirmed() {
    let detached = RemovalCheck {
        branch: None,
        ..unpushed_commits()
    };
    let path = std::path::Path::new("/replica");
    for check in [unsaved_files(), detached] {
        let refused = Removal::ForAll.verify_replica(&check, path).unwrap_err();
        assert!(refused.to_string().contains("/replica"), "{refused:#}");
        let manual = |unsaved| Removal::Manual {
            unsaved,
            inspection: InspectionPolicy::GitOnly,
            release_holds: true,
            taking: None,
            for_repository: false,
            moved: None,
            lives_on: false,
        };
        let seen = manual(&NOTHING);
        assert!(seen.verify_replica(&check, path).is_err(), "{check:?}");
        assert!(
            seen.of_child().verify_replica(&check, path).is_err(),
            "{check:?}"
        );
        let confirmed = manual(&UnsavedWork::All);
        assert!(confirmed.verify_replica(&check, path).is_ok(), "{check:?}");
        let below = confirmed.of_child().of_child();
        assert!(below.verify_replica(&check, path).is_ok(), "{check:?}");
    }
    assert!(Removal::ForAll.verify_replica(&clean(), path).is_ok());
}
