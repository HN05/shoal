use shoal_protocol::hub::{
    Nonce,
    link::{Hello, Intent, Signer, Transcript, Updates},
};

use super::{Exchange, Keys};

/// Each side's keys of one handshake: the member's, then the hub's.
pub(crate) fn linked() -> (Keys, Keys) {
    let (member, hub) = (Exchange::new().unwrap(), Exchange::new().unwrap());
    let transcript = Transcript {
        hello: Hello {
            version: "1.0.0".into(),
            nonce: Nonce::try_from([1u8; 32].as_slice()).unwrap(),
            exchange: member.public.clone(),
            instance: "desk".into(),
            updates: Updates::Follows,
            intent: Intent::Connect {
                member: "m1".to_owned().into(),
            },
        },
        hub_nonce: Nonce::try_from([2u8; 32].as_slice()).unwrap(),
        hub_exchange: hub.public.clone(),
    };
    (
        member.keys(&transcript, Signer::Member).unwrap(),
        hub.keys(&transcript, Signer::Hub).unwrap(),
    )
}

#[test]
fn each_side_opens_what_the_other_sealed_in_order() {
    let (mut member, mut hub) = linked();
    for frame in [b"ping", b"pong"] {
        let sealed = member.sending.seal(frame.to_vec());
        assert_eq!(hub.receiving.open(sealed).unwrap(), frame);
    }
    let sealed = hub.sending.seal(b"pong".to_vec());
    assert_eq!(member.receiving.open(sealed).unwrap(), b"pong");
}

#[test]
fn a_sealed_frame_hides_its_bytes_and_a_changed_one_does_not_open() {
    let (mut member, mut hub) = linked();
    let mut sealed = member.sending.seal(b"code ABCDEFGH".to_vec());
    assert!(!sealed.windows(8).any(|window| window == b"ABCDEFGH"));
    sealed[0] ^= 1;
    assert!(hub.receiving.open(sealed).is_err());
}

#[test]
fn a_replayed_or_skipped_frame_does_not_open() {
    let (mut member, mut hub) = linked();
    let first = member.sending.seal(b"ping".to_vec());
    hub.receiving.open(first.clone()).unwrap();
    assert!(hub.receiving.open(first).is_err());
    member.sending.seal(b"ping".to_vec());
    let third = member.sending.seal(b"ping".to_vec());
    assert!(hub.receiving.open(third).is_err());
}

#[test]
fn a_frame_sealed_without_the_link_key_does_not_open() {
    let (_, mut hub) = linked();
    let (mut stranger, _) = linked();
    let forged = stranger.sending.seal(b"ping".to_vec());
    assert!(hub.receiving.open(forged).is_err());
}

#[test]
fn a_nonce_holds_the_channel_then_the_frame_number() {
    let nonce = super::nonce(1, 2);
    let mut expected = [0; 12];
    expected[3] = 1;
    expected[11] = 2;
    assert_eq!(nonce.as_ref(), &expected);
}
