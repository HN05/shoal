use proptest::prelude::*;
use shoal_core::test_support::properties;

use super::*;

pub(crate) fn selector() -> impl Strategy<Value = Selector> {
    let owned = |kinds: &[Kind]| {
        (
            proptest::sample::select(kinds.to_vec()),
            proptest::option::of(0u64..1000),
            0u64..100_000,
        )
            .prop_map(|(kind, owner, number)| {
                let owner = kind.owner().and(owner);
                Selector::of(kind, owner, number).expect("a small number fits every kind")
            })
    };
    let alone: Vec<Kind> = (Kind::ALL.into_iter())
        .filter(|kind| kind.within().is_empty())
        .collect();
    let conversations = owned(Kind::Post.within())
        .prop_map(|selector| Conversation::of(selector).expect("a post's kinds are conversations"));
    let posts = (conversations, 1u32..1000).prop_map(|(conversation, number)| {
        Selector::Post(PostItem {
            conversation,
            number,
        })
    });
    let reviewed = owned(Kind::Review.within())
        .prop_map(|selector| Reviewed::of(selector).expect("a review's kinds are reviewed"));
    let reviews = (reviewed, 1u32..1000)
        .prop_map(|(reviewed, number)| Selector::Review(ReviewItem { reviewed, number }));
    prop_oneof![owned(&alone), posts, reviews, Just(Selector::ThisMachine)]
}

proptest! {
    #![proptest_config(properties::config())]

    #[test]
    fn a_printed_selector_parses_back(selector in selector()) {
        prop_assert_eq!(selector.to_string().parse::<Selector>(), Ok(selector));
    }

    #[test]
    fn a_selector_travels_as_its_text(selector in selector()) {
        let json = serde_json::to_value(selector).unwrap();
        prop_assert_eq!(json.as_str(), Some(&*selector.to_string()));
        prop_assert_eq!(serde_json::from_value::<Selector>(json).unwrap(), selector);
    }

    #[test]
    fn its_kind_is_the_prefix_it_prints(selector in selector()) {
        let text = selector.to_string();
        let item = text.rsplit('/').next().unwrap();
        prop_assert!(item.starts_with(selector.kind().prefix()), "{}", text);
    }
}

#[test]
fn an_owner_numbers_the_item_after_it() {
    assert_eq!(
        "r12/ci2765".parse(),
        Ok(Selector::Ci(RepositoryItem {
            repository: Some(RepositoryNumber::new(12)),
            number: 2765,
        }))
    );
    assert_eq!(
        "s3/t2".parse(),
        Ok(Selector::Thread(SpaceItem {
            space: Some(SpaceNumber::new(3)),
            number: 2,
        }))
    );
}

#[test]
fn a_post_follows_its_thread_issue_or_pr() {
    let thread = SpaceItem {
        space: Some(SpaceNumber::new(12)),
        number: 5,
    };
    assert_eq!(
        "s12/t5/post3".parse(),
        Ok(Selector::Post(PostItem {
            conversation: Conversation::Thread(thread),
            number: 3,
        }))
    );
    let issue = RepositoryItem {
        repository: Some(RepositoryNumber::new(12)),
        number: 42,
    };
    assert_eq!(
        "r12/i42/post1".parse(),
        Ok(Selector::Post(PostItem {
            conversation: Conversation::Issue(issue),
            number: 1,
        }))
    );
}

#[test]
fn a_review_follows_its_pr_or_space_and_alone_is_the_reader_s() {
    let pr = RepositoryItem {
        repository: None,
        number: 42,
    };
    assert_eq!(
        "pr42/review1".parse(),
        Ok(Selector::Review(ReviewItem {
            reviewed: Reviewed::Pr(pr),
            number: 1,
        }))
    );
    assert_eq!(
        "s3/review2".parse(),
        Ok(Selector::Review(ReviewItem {
            reviewed: Reviewed::Space(Some(SpaceNumber::new(3))),
            number: 2,
        }))
    );
    assert_eq!(
        "review2".parse(),
        Ok(Selector::Review(ReviewItem {
            reviewed: Reviewed::Space(None),
            number: 2,
        }))
    );
}

#[test]
fn a_post_or_review_after_another_kind_is_refused() {
    for text in [
        "post3",
        "ci4/post3",
        "s3/post1",
        "i42/review1",
        "s3/t2/review1",
    ] {
        let refusal = Selector::parse(text).unwrap_err();
        assert!(
            matches!(refusal, Refusal::Within { .. }),
            "{text}: {refusal}"
        );
    }
    let refusal = Selector::parse("post3").unwrap_err().to_string();
    assert!(refusal.contains("thread, issue or PR"), "{refusal}");
}

#[test]
fn an_item_without_its_owner_leaves_it_to_the_context() {
    assert_eq!(
        "pr42".parse(),
        Ok(Selector::Pr(RepositoryItem {
            repository: None,
            number: 42,
        }))
    );
}

#[test]
fn a_whole_selector_needs_its_prefix() {
    assert!(matches!(Selector::parse("12"), Err(Refusal::NoKind { .. })));
}

#[test]
fn a_kind_spelt_out_is_refused_with_its_prefix() {
    let refusal = Selector::parse("space12").unwrap_err();
    assert_eq!(
        refusal,
        Refusal::Spelling {
            text: "space12".into(),
            right: "s12".into()
        }
    );
    let refusal = Selector::parse("PR42").unwrap_err();
    assert!(matches!(refusal, Refusal::Spelling { right, .. } if right == "pr42"));
}

#[test]
fn an_owner_must_number_the_item() {
    for text in ["s3/pr4", "r3/t2", "i3/pr4"] {
        assert!(
            matches!(Selector::parse(text), Err(Refusal::Owner { .. })),
            "{text}"
        );
    }
    assert!(matches!(
        Selector::parse("r1/s3"),
        Err(Refusal::Owner { owner: None, .. })
    ));
}

#[test]
fn unknown_letters_and_chains_are_refused() {
    assert!(matches!(
        Selector::parse("x12"),
        Err(Refusal::Prefix { .. })
    ));
    assert!(matches!(
        Selector::parse("r1/pr2/ci3"),
        Err(Refusal::Chain(_))
    ));
    for text in ["", "s", "s1x", "s-1", "/pr2", "pr2/"] {
        assert!(Selector::parse(text).is_err(), "{text}");
    }
}

#[test]
fn a_number_its_kind_cannot_hold_is_refused() {
    assert!(matches!(
        Selector::parse("s99999999999"),
        Err(Refusal::TooLarge(_))
    ));
}
