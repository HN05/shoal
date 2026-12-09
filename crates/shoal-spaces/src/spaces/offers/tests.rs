use shoal_daemon_base::callers::reach::Question;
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

fn offers(question: Question, reached: Option<&[&str]>) -> Vec<(String, Offer)> {
    let reached = Reached {
        question,
        reached: reached.map(|ids| {
            (ids.iter())
                .map(|id| SpaceId::from((*id).to_owned()))
                .collect()
        }),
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
        offers(Question::Control, Some(&["own"])),
        [
            ("own".to_owned(), Offer::Accepted),
            ("other".to_owned(), Offer::Lacking),
        ]
    );
}

#[test]
fn a_read_command_takes_every_space_listed_for_its_caller() {
    let offered = offers(Question::Read, Some(&["own"]));
    assert!(offered.iter().all(|(_, offer)| *offer == Offer::Accepted));
}

#[test]
fn a_caller_that_controls_every_space_is_offered_each() {
    let offered = offers(Question::Control, None);
    assert!(offered.iter().all(|(_, offer)| *offer == Offer::Accepted));
}
