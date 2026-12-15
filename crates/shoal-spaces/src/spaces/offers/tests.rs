use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{Offer, Space};

use super::{Reached, judged};
use crate::target_checks::Facts;

fn chats(ids: &[&str]) -> Vec<Space> {
    let path = std::path::Path::new("/");
    (ids.iter())
        .map(|id| shoal_protocol::test_support::chat(id, None, "chat", path))
        .collect()
}

fn ids(ids: &[&str]) -> Vec<SpaceId> {
    (ids.iter())
        .map(|id| SpaceId::from((*id).to_owned()))
        .collect()
}

fn offers(need: Need, reached: Option<&[&str]>, read_worktrees: &[&str]) -> Vec<(String, Offer)> {
    let reached = Reached {
        need,
        reached: reached.map(ids),
        read_worktrees: ids(read_worktrees),
    };
    let judged = judged(None, &chats(&["own", "other"]), &Facts::default(), &reached);
    (judged.into_iter())
        .map(|judged| (judged.space.to_string(), judged.offer))
        .collect()
}

/// A command that controls the space it picks lacks a space its caller
/// only reads, so its picker leaves that space out.
#[test]
fn a_control_command_lacks_a_space_its_caller_does_not_control() {
    assert_eq!(
        offers(Need::Control, Some(&["own"]), &["other"]),
        [
            ("own".to_owned(), Offer::Accepted),
            ("other".to_owned(), Offer::Lacking),
        ]
    );
}

#[test]
fn a_read_command_takes_every_space_listed_for_its_caller() {
    let offered = offers(Need::Read(Reading::Only), Some(&["own"]), &[]);
    assert!(offered.iter().all(|(_, offer)| *offer == Offer::Accepted));
}

#[test]
fn a_caller_that_controls_every_space_is_offered_each() {
    let offered = offers(Need::Control, None, &[]);
    assert!(offered.iter().all(|(_, offer)| *offer == Offer::Accepted));
}

/// A request that only reads takes a space whose worktree its caller's
/// space reads, though it asks the control question of it.
#[test]
fn a_reading_command_takes_a_space_whose_worktree_its_caller_reads() {
    let offered = offers(
        Need::ReadControlled(Reading::Only),
        Some(&["own"]),
        &["other"],
    );
    assert!(offered.iter().all(|(_, offer)| *offer == Offer::Accepted));
}
