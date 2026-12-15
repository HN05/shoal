use super::*;
use crate::reviews::{ReviewState, Severity};
use crate::stand_in::finding;

/// Influences' records, which take every part of their shape.
pub(super) fn influences() -> Vec<StoredInfluences> {
    let influences = serde_json::json!([
        {
            "reviewer": "reviewer",
            "influences": [
                {"kind": "message", "by": "work", "at": 1, "reviews": [3]},
                {"kind": "task", "by": "work", "at": 2, "reviews": [3, 2]},
                {"kind": "conversion", "by": "parent", "at": 3},
                {"kind": "permissions", "by": "work", "at": 4},
            ],
        },
        {
            "reviewer": "other",
            "influences": [
                {
                    "kind": "message", "by": "work", "at": 1, "reviews": [5],
                    "copy_of": {"reviewer": "reviewer", "index": 0},
                },
            ],
        },
    ]);
    serde_json::from_value(influences).unwrap()
}

/// A finished review `id` with one finding, open unless `resolved`.
fn finished(id: i64, resolved: bool) -> Review {
    let mut thread = finding(1, "src/a.rs", Severity::Blocker, "It panics.");
    if resolved {
        thread.resolution = Some(shoal_protocol::threads::Resolution {
            outcome: shoal_protocol::threads::Outcome::Fixed,
            by: shoal_protocol::threads::Sender::Space,
            by_space: Some("work".into()),
            resolved_at: UnixTime::from_seconds(2),
        });
    }
    let review: Review = serde_json::from_value(serde_json::json!({
        "id": id, "number": 1, "workspace_id": "work", "workspace": "fix-login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
        "state": ReviewState::Finished.as_str(), "created_at": 0,
    }))
    .unwrap();
    Review {
        threads: vec![thread],
        ..review
    }
}

#[test]
fn an_influence_touches_the_pending_review_and_those_with_open_findings() {
    let finished = [finished(1, true), finished(2, false)];
    assert_eq!(
        touched(vec![ReviewId(3)], &finished),
        [ReviewId(3), ReviewId(2)]
    );
    assert_eq!(touched(Vec::new(), &finished[..1]), []);
    // Each review of a series its reviewer has yet to submit.
    assert_eq!(
        touched(vec![ReviewId(3), ReviewId(4)], &finished[..1]),
        [ReviewId(3), ReviewId(4)]
    );
}

#[test]
fn a_broadcast_reaches_a_reviewer_the_sender_controls_in_its_repository() {
    let (repo, other) = (RepositoryId::from("repo"), RepositoryId::from("other"));
    assert!(broadcast_reaches(true, Some(&repo), None));
    assert!(broadcast_reaches(true, Some(&repo), Some(&repo)));
    assert!(!broadcast_reaches(true, Some(&other), Some(&repo)));
    assert!(!broadcast_reaches(false, Some(&repo), None));
    assert!(
        !broadcast_reaches(true, None, None),
        "a reviewer gone meanwhile"
    );
}

#[test]
fn an_agreement_brings_every_earlier_influence_into_its_review() {
    let mut influences = influences().remove(0).influences;
    assert!(touch_all(&mut influences, ReviewId(2)));
    assert!(
        (influences.iter()).all(|influence| influence.reviews.contains(&ReviewId(2))),
        "{influences:?}"
    );
    assert_eq!(influences[1].reviews, [ReviewId(3), ReviewId(2)]);
    assert!(
        !touch_all(&mut influences, ReviewId(2)),
        "none is new to it"
    );
}

#[test]
fn another_reviewer_s_review_gets_a_copy_of_each_influence_once() {
    let heard = influences().remove(0).influences;
    let (agreeing, other) = (SpaceId::from("reviewer"), SpaceId::from("other"));
    let mut copies = Vec::new();
    let copy = |copies: &mut Vec<_>, heard: &[StoredInfluence], id| {
        copy_into((&other, copies), (&agreeing, heard), ReviewId(id))
    };
    assert!(copy(&mut copies, &heard, 5));
    assert_eq!(copies.len(), heard.len());
    assert!(
        (copies.iter()).all(|influence| influence.reviews == [ReviewId(5)]),
        "{copies:?}"
    );
    assert!(!copy(&mut copies, &heard, 5), "copied already");
    assert!(copy(&mut copies, &heard[..1], 6));
    assert_eq!(copies.len(), heard.len() + 1);
}

#[test]
fn a_copy_tells_an_influence_from_another_in_the_same_second() {
    let heard = influences().remove(0).influences;
    let (agreeing, other) = (SpaceId::from("reviewer"), SpaceId::from("other"));
    // The other reviewer's own message, by the same space in the same
    // second as the first one heard.
    let mut own = vec![StoredInfluence {
        reviews: vec![ReviewId(5)],
        ..heard[0].clone()
    }];
    assert!(copy_into(
        (&other, &mut own),
        (&agreeing, &heard[..1]),
        ReviewId(5)
    ));
    assert_eq!(own.len(), 2, "{own:?}");
}

/// Influences on one reviewer: originals and copies of influences first
/// recorded on the reviewers `a`, `b` and `c`, touching reviews 1 to 4.
fn recorded() -> impl proptest::strategy::Strategy<Value = Vec<StoredInfluence>> {
    use proptest::prelude::*;
    let kinds = prop_oneof![
        Just(InfluenceKind::Message),
        Just(InfluenceKind::Task),
        Just(InfluenceKind::Conversion),
        Just(InfluenceKind::Permissions),
    ];
    let origin = prop_oneof![Just("a"), Just("b"), Just("c")]
        .prop_flat_map(|reviewer| (Just(reviewer), 0..4usize))
        .prop_map(|(reviewer, index)| Origin {
            reviewer: reviewer.into(),
            index,
        });
    let influence = (
        kinds,
        prop_oneof![Just("work"), Just("parent")],
        0..3i64,
        proptest::collection::btree_set(1..5i64, 0..4),
        proptest::option::of(origin),
    )
        .prop_map(|(kind, by, at, reviews, copy_of)| StoredInfluence {
            kind,
            by: by.into(),
            at: UnixTime::from_seconds(at),
            reviews: reviews.into_iter().map(ReviewId).collect(),
            copy_of,
        });
    proptest::collection::vec(influence, 0..6)
}

/// Where each of `influences`, those on `reviewer`, was recorded first.
fn origins(reviewer: &SpaceId, influences: &[StoredInfluence]) -> Vec<Origin> {
    (influences.iter().enumerate())
        .map(|(index, influence)| influence.origin(reviewer, index))
        .collect()
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn touching_brings_each_influence_into_the_review_once(
        influences in recorded(),
        id in 1..6i64,
    ) {
        let id = ReviewId(id);
        let mut touched = influences.clone();
        let new = touch_all(&mut touched, id);
        proptest::prop_assert_eq!(
            new,
            influences.iter().any(|influence| !influence.reviews.contains(&id))
        );
        proptest::prop_assert_eq!(touched.len(), influences.len());
        for (after, before) in touched.iter().zip(&influences) {
            proptest::prop_assert!(after.reviews.contains(&id), "{after:?}");
            let kept = StoredInfluence { reviews: before.reviews.clone(), ..after.clone() };
            proptest::prop_assert_eq!(&kept, before);
        }
        let again = touched.clone();
        proptest::prop_assert!(!touch_all(&mut touched, id));
        proptest::prop_assert_eq!(touched, again);
    }

    #[test]
    fn copying_brings_each_heard_origin_into_the_review_once(
        held in recorded(),
        heard in recorded(),
        id in 1..6i64,
    ) {
        let id = ReviewId(id);
        let (reviewer, agreeing) = (SpaceId::from("b"), SpaceId::from("a"));
        let mut copied = held.clone();
        let new = copy_into((&reviewer, &mut copied), (&agreeing, &heard), id);
        proptest::prop_assert_eq!(&copied[..held.len()], &held[..]);
        proptest::prop_assert_eq!(new, copied.len() > held.len());
        let touching: Vec<Origin> = (origins(&reviewer, &copied).into_iter())
            .zip(&copied)
            .filter(|(_, influence)| influence.reviews.contains(&id))
            .map(|(origin, _)| origin)
            .collect();
        let heard_origins = origins(&agreeing, &heard);
        for origin in &heard_origins {
            proptest::prop_assert!(touching.contains(origin), "{origin:?} in {copied:?}");
        }
        for copy in &copied[held.len()..] {
            proptest::prop_assert_eq!(&copy.reviews, &vec![id]);
            let origin = copy.copy_of.clone().expect("a copy names its origin");
            proptest::prop_assert!(heard_origins.contains(&origin), "{copy:?}");
        }
        let again = copied.clone();
        proptest::prop_assert!(!copy_into((&reviewer, &mut copied), (&agreeing, &heard), id));
        proptest::prop_assert_eq!(copied, again);
    }
}
