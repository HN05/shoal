use shoal_ids::member_ids::MemberId;

use super::{Followed, Installing, RETRY, homebrew_reaches, reads_state, still_follows};
use crate::test_support::joined;

#[tokio::test(start_paused = true)]
async fn a_version_is_acted_on_again_only_while_it_is_not_installed() {
    let followed = Followed::default();
    assert!(followed.take("0.2.0"));
    assert!(!followed.take("0.2.0"));
    // Another version is acted on at once.
    assert!(followed.take("0.3.0"));
    tokio::time::advance(RETRY).await;
    assert!(followed.take("0.3.0"));
    followed.installed("0.3.0");
    tokio::time::advance(RETRY).await;
    assert!(!followed.take("0.3.0"));
}

#[test]
fn a_later_refusal_supersedes_the_version_followed_before() {
    let followed = Followed::default();
    assert!(followed.take("1.0.0"));
    assert!(followed.take("1.1.0"));
    assert!(!followed.latest("1.0.0"), "1.0.0 finished downloading last");
    assert!(followed.latest("1.1.0"));
}

#[test]
fn a_welcome_supersedes_every_follow_under_way() {
    let followed = Followed::default();
    assert!(followed.take("1.1.0"));
    followed.welcomed();
    assert!(Installing::Refused.superseded(&followed, "1.1.0"));
    assert!(!Installing::Switched.superseded(&followed, "1.1.0"));
}

#[test]
fn a_release_older_than_the_state_is_never_installed() {
    assert!(reads_state(380, 380));
    assert!(!reads_state(379, 380));
}

#[test]
fn homebrew_never_reaches_a_release_older_than_this_one() {
    assert!(!homebrew_reaches("0.0.1"));
    assert!(homebrew_reaches(env!("CARGO_PKG_VERSION")));
    assert!(homebrew_reaches("999.0.0"));
}

#[test]
fn a_follow_installs_only_while_the_machine_is_the_member_the_hub_refused() {
    let laptop = MemberId::from("laptop".to_owned());
    let refused = Some(&laptop);
    assert!(still_follows(Some(&joined("laptop", false)), refused));
    // It left the hub, joined it again, or the hub revoked it.
    assert!(!still_follows(None, refused));
    assert!(!still_follows(Some(&joined("desk", false)), refused));
    assert!(!still_follows(Some(&joined("laptop", true)), refused));
}
