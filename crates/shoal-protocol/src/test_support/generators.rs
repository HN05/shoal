//! Generators of the protocol's values for the property tests of crates
//! that use this one. Their flags, lists and options shrink towards false,
//! empty and none.
use proptest::{collection::vec, option, prelude::*};
use shoal_ids::space_ids::SpaceNumber;
use shoal_refs::test_support::commit;

use crate::{
    approvals::{DecisionStatus, MergeSpecification, Specification, UnmergeSpecification},
    attaching::{ChosenSession, FromSession, TerminalSize, ToSession},
    forge::items::action::MergeMethod,
    item_numbers::ItemNumber,
    model::{Completion, HandedBack, Head, MergePush, Space, SpaceTask, StartingCommit},
    sessions::{HostName, Origin},
    state::WorkspaceState,
};

/// Any completion, with a few files handed back at most.
pub fn completion() -> impl Strategy<Value = Completion> {
    let results = vec(handed_back(), 0..4);
    let texts = (option::of(line()), option::of(line()));
    (commit(), any::<bool>(), any::<bool>(), results, texts).prop_map(
        |(head, cleanup, integrated, results, (summary, error))| Completion {
            head,
            cleanup,
            integrated,
            results,
            summary,
            error,
        },
    )
}

/// Any frame a viewer sends.
pub fn to_session() -> impl Strategy<Value = ToSession> {
    let size = any::<(u16, u16)>().prop_map(|(rows, columns)| TerminalSize { rows, columns });
    prop_oneof![
        vec(any::<u8>(), 0..64).prop_map(ToSession::Keys),
        size.prop_map(ToSession::Resize),
    ]
}

/// Any frame an attach's machine sends, the session it chose in any host.
pub fn from_session() -> impl Strategy<Value = FromSession> {
    let host = proptest::sample::select(HostName::ALL);
    let chosen = (line(), host, line()).prop_map(|(name, host, place)| ChosenSession {
        name,
        place: Origin::created(host, place),
    });
    prop_oneof![
        vec(any::<u8>(), 0..64).prop_map(FromSession::Screen),
        chosen.prop_map(FromSession::Session),
        any::<bool>().prop_map(FromSession::Left),
        any::<i32>().prop_map(FromSession::Exited),
    ]
}

/// The number of a thread or approval request of any space.
pub fn item_number() -> impl Strategy<Value = ItemNumber> {
    (any::<u32>(), any::<u32>()).prop_map(|(space, item)| ItemNumber {
        space: SpaceNumber::new(space),
        item,
    })
}

/// Any space of the four a record holds: one without a repository, one in a
/// repository without a worktree, a task's space, and one with a worktree,
/// on a branch or at a commit, in any state.
pub fn space() -> impl Strategy<Value = Space> {
    let path = std::path::Path::new("/work/space");
    prop_oneof![
        Just(super::chat("root", None, "orchestrate", path)),
        Just(super::chat("talk", Some("repo"), "chat", path)),
        prop_oneof![Just(SpaceTask::SeedBuild), Just(SpaceTask::CiJob)].prop_map(move |task| {
            let mut space = super::chat("task", Some("repo"), "worker", path);
            space.instead.task = Some(task);
            space
        }),
        worktree_space(),
    ]
}

/// A space with a worktree, whose head, state and setup vary.
fn worktree_space() -> impl Strategy<Value = Space> {
    let head = prop_oneof![
        "[a-z]{1,8}".prop_map(|branch| Head::Branch(branch.as_str().into())),
        commit().prop_map(|commit| Head::Commit(StartingCommit {
            commit,
            made_for: None,
        })),
    ];
    let state = proptest::sample::select(WorkspaceState::ALL);
    let builds_on = option::of(1..1000_u64);
    (head, state, any::<bool>(), builds_on).prop_map(|(head, state, setup_skipped, builds_on)| {
        let path = std::path::Path::new("/work/fix");
        let mut workspace = super::workspace("fix", "repo", "fix", path);
        let worktree = &mut workspace.repository.worktree;
        (worktree.head, worktree.state) = (head, state);
        (worktree.setup_skipped, worktree.builds_on) = (
            setup_skipped,
            builds_on.map(crate::forge::numbers::PullNumber::new),
        );
        Space::from(workspace)
    })
}

/// Any status of an approval request.
pub fn decision_status() -> impl Strategy<Value = DecisionStatus> {
    prop_oneof![
        Just(DecisionStatus::Pending),
        Just(DecisionStatus::Approved),
        Just(DecisionStatus::Denied),
        Just(DecisionStatus::Outdated),
        Just(DecisionStatus::Withdrawn),
    ]
}

/// What a merge or an unmerge request binds.
pub fn merge_binding() -> impl Strategy<Value = Specification> {
    prop_oneof![
        merge_specification().prop_map(Specification::Merge),
        unmerge_specification().prop_map(Specification::Unmerge),
    ]
}

fn merge_specification() -> impl Strategy<Value = MergeSpecification> {
    let method = prop_oneof![
        Just(MergeMethod::Merge),
        Just(MergeMethod::Rebase),
        Just(MergeMethod::Squash),
    ];
    let push = ("[a-z]{1,8}", "refs/heads/[a-z]{1,8}")
        .prop_map(|(remote, reference)| MergePush { remote, reference });
    (
        ("[a-z]{1,8}", commit(), method),
        (option::of(line()), option::of(push), option::of(commit())),
        vec("[a-z./]{1,12}", 0..3),
    )
        .prop_map(
            |((branch, head, method), (message, push, unpushed), changed_on_both_sides)| {
                MergeSpecification {
                    branch: branch.into(),
                    head,
                    method,
                    message,
                    push,
                    unpushed,
                    changed_on_both_sides,
                }
            },
        )
}

fn unmerge_specification() -> impl Strategy<Value = UnmergeSpecification> {
    (any::<i64>(), "[a-z]{1,8}", commit(), commit()).prop_map(|(merge, branch, source, result)| {
        UnmergeSpecification {
            merge,
            branch: branch.into(),
            source,
            result,
        }
    })
}

fn handed_back() -> impl Strategy<Value = HandedBack> {
    (any::<i64>(), line()).prop_map(|(id, name)| HandedBack { id, name })
}

/// Printable ASCII, short enough to read in a failure.
fn line() -> impl Strategy<Value = String> {
    "[ -~]{0,24}"
}
