use super::*;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::model::Branch;

fn plan(source: PendingSource) -> PendingWorktree {
    PendingWorktree {
        source,
        git_profile: None,
        mode: None,
        outputs: crate::config::modes::BuildOutputs::Seeded,
    }
}

fn existing(remote: Option<&str>, base: Option<PendingBase>) -> PendingSource {
    PendingSource::Existing {
        branch: Branch {
            name: "topic".into(),
            remote: remote.map(str::to_owned),
        },
        base,
    }
}

#[test]
fn a_package_carries_a_preparation_from_a_ref_or_a_remote_branch() {
    let new = |base: Option<&str>| PendingSource::New {
        base: base.map(|base| PendingBase::Ref(base.into())),
        files: None,
    };
    assert_eq!(plan(new(None)).carried(), Some((PreparedBranch::New, None)));
    assert_eq!(
        plan(new(Some("origin/main"))).carried(),
        Some((PreparedBranch::New, Some("origin/main".into())))
    );
    let remote = existing(Some("origin"), Some(PendingBase::Ref("main".into())));
    assert_eq!(
        plan(remote).carried(),
        Some((PreparedBranch::Remote, Some("main".into())))
    );
}

#[test]
fn a_preparation_from_what_only_this_machine_has_stays() {
    let staying = [
        existing(None, None),
        existing(Some("origin"), Some(PendingBase::Space("s1".into()))),
        PendingSource::New {
            base: Some(PendingBase::Space("s1".into())),
            files: None,
        },
        PendingSource::New {
            base: Some(PendingBase::Ref("main".into())),
            files: Some("0123abcd".into()),
        },
        PendingSource::Commit {
            head: "0123abcd".into(),
            files: None,
        },
        PendingSource::Moved {
            head: "0123abcd".into(),
        },
        PendingSource::Copy {
            workspace: "s1".into(),
            checkpoint: None,
        },
        PendingSource::Restore {
            checkpoint: CheckpointNumber::from(3),
            base: None,
        },
        PendingSource::Outside {
            path: "/elsewhere".into(),
        },
    ];
    for source in staying {
        assert_eq!(plan(source.clone()).carried(), None, "{source:?}");
    }
}

#[test]
fn a_preparation_with_a_git_profile_or_a_converted_chat_stays() {
    let new = PendingSource::New {
        base: None,
        files: None,
    };
    let profiled = PendingWorktree {
        git_profile: Some("work".into()),
        ..plan(new.clone())
    };
    assert_eq!(profiled.carried(), None);
    let converting = PendingWorktree {
        mode: Some("worker".into()),
        ..plan(new)
    };
    assert_eq!(converting.carried(), None);
}
