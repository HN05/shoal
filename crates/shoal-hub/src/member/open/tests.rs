use shoal_core::config::Config;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{
        MemberKind,
        link::{
            Frame, Hello, HubVersion, Intent, Joining, Opening, Refusal, RefusalProof,
            RefusalReason, Updates,
        },
    },
    protocol::{Method, Request},
};

use super::{Expected, Opened, refusal_proof};
use crate::{
    identity::{Identity, KeyPair, nonce, verify},
    sealing::Exchange,
    stand_in,
    transport::{Channel, tests::pair},
};

fn identity() -> Identity {
    Identity::new(&KeyPair::generate().unwrap()).unwrap()
}

fn hello(intent: Intent) -> Hello {
    Hello {
        version: "0.0.1".into(),
        nonce: nonce(),
        exchange: Exchange::new().unwrap().public,
        instance: "laptop".into(),
        updates: Updates::Follows,
        intent,
    }
}

fn version_refusal(version: Option<HubVersion>) -> Refusal {
    Refusal {
        reason: RefusalReason::Version,
        message: "update".into(),
        version,
        challenge: Some(nonce()),
    }
}

#[test]
fn a_machine_proves_its_key_only_to_a_challenge_of_its_membership() {
    let key = identity();
    let member = MemberId::generate();
    let connecting = hello(Intent::Connect {
        member: member.clone(),
    });
    let refusal = version_refusal(None);

    let proof = refusal_proof(&refusal, &connecting, &key).unwrap();
    let challenge = refusal.challenge.as_ref().unwrap();
    let signed = RefusalProof::signed(&member, "0.0.1", &connecting.nonce, challenge);
    assert!(verify(&key.public, &signed, &proof.signature));

    let unchallenged = Refusal {
        challenge: None,
        ..refusal.clone()
    };
    assert_eq!(refusal_proof(&unchallenged, &connecting, &key), None);
    let joining = hello(Intent::Join(Joining {
        kind: MemberKind::Machine,
        name: "laptop".into(),
        key: key.public.clone(),
    }));
    assert_eq!(refusal_proof(&refusal, &joining, &key), None);
}

/// Open a link as a member over a channel whose other side refuses it for
/// its version, which the hub's key `signer` signs, and return the proof
/// the machine answered with, if any.
async fn answer_to(signer: &Identity, expected: &Identity) -> Option<RefusalProof> {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let (ours, mut theirs) = pair();
    let member = MemberId::generate();
    let opening = async {
        let (mut ours, key): (Channel, _) = (ours, identity());
        let intent = Intent::Connect { member };
        let expected = Expected::Key(expected.public.clone());
        let opened = hub.open_on(&mut ours, intent, &key, None, expected, Updates::Follows);
        let opened = opened.await.unwrap();
        assert!(matches!(opened, Opened::Refused(_)), "the link opened");
    };
    let refusing = async {
        let request: Request = theirs.expect().await.unwrap();
        let Method::HubLink(Opening::HubLink(hello)) = request.method else {
            panic!("the machine opened no hub link");
        };
        let hello: Hello = serde_json::from_value(hello).unwrap();
        let signature = signer.sign(&HubVersion::signed("9.9.9", 1, &hello.nonce));
        let version = HubVersion {
            version: "9.9.9".into(),
            schema: 1,
            key: signer.public.clone(),
            signature,
        };
        let refused = Frame::Refused(version_refusal(Some(version)));
        theirs.send_json(&refused).await.unwrap();
        theirs.receive::<RefusalProof>().await.unwrap()
    };
    tokio::join!(opening, refusing).1
}

#[tokio::test]
async fn a_machine_answers_the_refusal_of_the_hub_it_paired_with() {
    let hub = identity();
    assert!(answer_to(&hub, &hub).await.is_some());
}

#[tokio::test]
async fn a_machine_answers_no_refusal_another_key_signed() {
    let (hub, other) = (identity(), identity());
    assert_eq!(answer_to(&other, &hub).await, None);
}
