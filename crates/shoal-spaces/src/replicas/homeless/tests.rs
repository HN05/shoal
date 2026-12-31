use proptest::prelude::*;
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeNumber;
use shoal_protocol::hub::worktrees::NumberedWorktree;

use super::*;

fn replica(home_gone: Option<HomeGone>) -> StoredReplica {
    StoredReplica {
        worktree_id: WorktreeId::from("work".to_owned()),
        home: MemberId::from("desktop".to_owned()),
        head: "a".repeat(40).parse().unwrap(),
        branch: None,
        files: "b".repeat(40).parse().unwrap(),
        synced: Some(0),
        home_gone,
    }
}

fn answer(homeless: bool, numbered: bool) -> WorktreeNumbering {
    let work = WorktreeId::from("work".to_owned());
    WorktreeNumbering {
        homeless: homeless.then(|| work.clone()).into_iter().collect(),
        numbers: (numbered.then_some(work).into_iter())
            .map(|worktree| NumberedWorktree {
                worktree,
                number: WorktreeNumber::new(12),
            })
            .collect(),
        ..WorktreeNumbering::default()
    }
}

#[test]
fn a_replica_is_marked_while_the_hub_lists_it_without_a_home() {
    let known = replica(None);
    let marked = |replica: &StoredReplica, homeless, numbered| {
        super::marked(replica, &answer(homeless, numbered))
    };

    assert_eq!(marked(&known, true, false), Some(HomeGone::Untold));
    assert_eq!(marked(&known, false, true), None);
    let told = replica(Some(HomeGone::ToldItStays));
    assert_eq!(marked(&told, false, true), None);
}

proptest! {
    #[test]
    fn spaces_told_once_stay_told_until_the_home_is_back(
        answers in proptest::collection::vec(any::<bool>(), 0..8),
    ) {
        let mut told = replica(Some(HomeGone::ToldItStays));
        for homeless in answers {
            told.home_gone = marked(&told, &answer(homeless, false));
        }
        prop_assert_eq!(told.home_gone, Some(HomeGone::ToldItStays));
    }
}
