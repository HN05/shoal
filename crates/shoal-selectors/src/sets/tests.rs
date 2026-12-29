use proptest::prelude::*;
use shoal_core::test_support::properties;
use shoal_ids::member_ids::MemberNumber;
use shoal_ids::repository_ids::RepositoryNumber;

use super::*;
use crate::{Filter, Term};

fn set() -> impl Strategy<Value = Set> {
    let first = proptest::sample::select(Relation::ALL.to_vec());
    let ways = proptest::collection::vec((any::<prop::sample::Index>(), 0..3u8), 0..3);
    let picks = proptest::collection::vec(proptest::option::of(clauses()), 5);
    (
        first,
        crate::selectors::tests::selector(),
        any::<bool>(),
        any::<bool>(),
        ways,
        picks,
    )
        .prop_map(|(relation, selector, alone, narrowed, ways, picks)| {
            let (from, kind) = relation.step();
            let from = Selector::of(from, None, selector.number()).filter(|_| !alone);
            let mut steps = vec![Step {
                way: Way::To(kind),
                filters: None,
                predicate: None,
            }];
            let mut last = kind;
            for (next, way) in ways {
                let onward = last.steps();
                let down: Vec<Kind> = (onward.iter().copied())
                    .filter(|kind| kind.children().is_some())
                    .collect();
                let way = match way {
                    1 if last.children().is_some() => Way::Up,
                    2 if !down.is_empty() => Way::Down(*next.get(&down)),
                    _ if !onward.is_empty() => Way::To(*next.get(&onward)),
                    _ => break,
                };
                last = match way {
                    Way::To(kind) | Way::Down(kind) => kind,
                    Way::Itself | Way::Up => last,
                };
                steps.push(Step {
                    way,
                    filters: None,
                    predicate: None,
                });
            }
            if narrowed && from.is_some_and(|from| !from.kind().filters().is_empty()) {
                let itself = Step {
                    way: Way::Itself,
                    filters: None,
                    predicate: None,
                };
                steps.insert(0, itself);
            }
            let mut set = Set { from, steps };
            let kinds: Vec<Kind> = set.walk().iter().map(|walk| walk.kind).collect();
            for ((step, kind), pick) in set.steps.iter_mut().zip(kinds).zip(picks) {
                step.filters = match (kind.filters(), pick) {
                    ([], _) | (_, None) => None,
                    (taken, Some(clauses)) => Some(filters(taken, clauses)),
                };
            }
            // A narrowed entity names what narrows it.
            if set.steps[0].way == Way::Itself && set.steps[0].filters.is_none() {
                set.steps.remove(0);
            }
            set
        })
}

type Clauses = Vec<Vec<(prop::sample::Index, bool)>>;

fn clauses() -> impl Strategy<Value = Clauses> {
    let term = (any::<prop::sample::Index>(), any::<bool>());
    proptest::collection::vec(proptest::collection::vec(term, 1..3), 1..3)
}

fn filters(taken: &[Filter], clauses: Clauses) -> Filters {
    let term = |(pick, negated): (prop::sample::Index, bool)| Term {
        filter: *pick.get(taken),
        negated,
    };
    let clauses = (clauses.into_iter())
        .map(|clause| clause.into_iter().map(term).collect())
        .collect();
    Filters { clauses }
}

proptest! {
    #![proptest_config(properties::config())]

    #[test]
    fn a_printed_set_parses_back(set in set()) {
        let query = Query::Set(set);
        prop_assert_eq!(query.to_string().parse::<Query>(), Ok(query));
    }

    #[test]
    fn a_selector_of_one_entity_is_one(selector in crate::selectors::tests::selector()) {
        prop_assert_eq!(selector.to_string().parse::<Query>(), Ok(Query::One(selector)));
    }
}

fn walk(text: &str) -> Vec<Walk> {
    match text.parse() {
        Ok(Query::Set(set)) => set.walk(),
        other => panic!("{text} is no set: {other:?}"),
    }
}

#[test]
fn a_kind_without_a_number_is_the_set_one_step_away() {
    let Ok(Query::Set(set)) = "m1/s".parse() else {
        panic!("m1/s is a set");
    };
    assert_eq!(set.from(), Some(Selector::Machine(MemberNumber::new(1))));
    assert_eq!(set.kind(), Kind::Space);
    assert_eq!(walk("m1/s")[0].relation, Some(Relation::MachineSpaces));
}

#[test]
fn a_relations_default_filter_yields_to_an_explicit_one() {
    let filters = |text: &str| (walk(text).pop()?.filters).map(|filters| filters.to_string());
    assert_eq!(filters("r12/pr").as_deref(), Some(":open"));
    assert_eq!(filters("r12/pr:merged").as_deref(), Some(":merged"));
    assert_eq!(filters("r12/ci").as_deref(), Some(":queued,running"));
    assert_eq!(filters("m1/s"), None);
    assert_eq!(filters("pr").as_deref(), Some(":open"));
}

#[test]
fn a_kind_alone_takes_its_entities_from_the_context() {
    let Ok(Query::Set(set)) = "pr:failing".parse() else {
        panic!("pr:failing is a set");
    };
    assert_eq!((set.from(), set.kind()), (None, Kind::Pr));
    assert_eq!(set.walk()[0].relation, None);
}

#[test]
fn each_step_of_a_chain_steps_from_the_set_before_it() {
    let walked = walk("m1/s:-done/pr:open/ci");
    let relations: Vec<_> = walked.iter().map(|walk| walk.relation).collect();
    assert_eq!(
        relations,
        [
            Some(Relation::MachineSpaces),
            Some(Relation::SpacePrs),
            Some(Relation::PrRuns)
        ]
    );
    let filters: Vec<_> = (walked.iter())
        .map(|walk| walk.filters.as_ref().map(ToString::to_string))
        .collect();
    assert_eq!(filters, [Some(":-done".into()), Some(":open".into()), None]);
}

#[test]
fn down_and_up_follow_the_hierarchy_of_their_kind() {
    let ways: Vec<Way> = walk("m1//s/..").iter().map(|walk| walk.way).collect();
    assert_eq!(ways, [Way::Down(Kind::Space), Way::Up]);
    assert_eq!(walk("i42/..")[0].kind, Kind::Issue);
    assert_eq!(walk("r12//pr")[0].relation, Some(Relation::RepositoryPrs));
    for text in ["m1//m", "r12/..", "s3//t", "s3/t/.."] {
        let refusal = text.parse::<Query>().unwrap_err();
        assert!(
            matches!(refusal, Refusal::Hierarchy { .. }),
            "{text}: {refusal}"
        );
    }
}

#[test]
fn a_misplaced_slash_or_up_is_malformed() {
    for text in ["//s", "m1//", "m1///s", "m1//..", "../pr", "..", "m1/:open"] {
        let refusal = text.parse::<Query>().unwrap_err();
        assert_eq!(refusal, Refusal::Malformed(text.into()), "{text}");
    }
}

#[test]
fn a_step_no_relation_takes_is_refused_naming_those_that_lead_on() {
    let refusal = "t5/pr".parse::<Query>().unwrap_err();
    assert!(matches!(
        refusal,
        Refusal::Step {
            from: Kind::Thread,
            to: Kind::Pr,
            ..
        }
    ));
    let message = refusal.to_string();
    // Shoal keeps no records of a thread's alerts, so `/a` is no way on.
    assert!(message.ends_with("a step reaches /s"), "{message}");
}

#[test]
fn an_entity_after_a_step_is_refused() {
    let refusal = "m1/s/pr42".parse::<Query>().unwrap_err();
    assert_eq!(refusal, Refusal::Chain("m1/s/pr42".into()));
}

#[test]
fn an_owned_item_steps_on_after_its_owner() {
    let Ok(Query::Set(set)) = "r12/pr42/s".parse() else {
        panic!("r12/pr42/s is a set");
    };
    assert_eq!(set.walk()[0].relation, Some(Relation::PrSpaces));
    assert_eq!(set.to_string(), "r12/pr42/s");
}

#[test]
fn a_narrowed_entity_is_a_set_that_starts_with_itself() {
    let walked = walk("r12/pr42:merged/s:-done");
    let ways: Vec<Way> = walked.iter().map(|walk| walk.way).collect();
    assert_eq!(ways, [Way::Itself, Way::To(Kind::Space)]);
    assert_eq!((walked[0].kind, walked[0].relation), (Kind::Pr, None));
    assert_eq!(walked[1].relation, Some(Relation::PrSpaces));
    for text in [
        "pr42:merged",
        "r12/ci2765:-queued:-running",
        "s3/review2:finished,cancelled",
        "m1[memory/free>20GiB]",
        "r12/pr42[title=\"a/b\"]/s",
        "s12:blocked//s",
    ] {
        assert_eq!(text.parse::<Query>().unwrap().to_string(), text);
    }
}

/// `-` negates one term and `,` takes either, so `:-queued,running` keeps a
/// run that is running.
#[test]
fn a_run_that_ended_is_neither_queued_nor_running() {
    let keeps = |text: &str, state| {
        let filters = walk(text).remove(0).filters.expect("it filters");
        filters.keeps(|filter| filter == state)
    };
    assert!(keeps("ci1:-queued,running", Filter::Running));
    for ended in ["ci1:-queued:-running", "ci1:passed,failed,cancelled"] {
        assert!(!keeps(ended, Filter::Queued) && !keeps(ended, Filter::Running));
        assert!(keeps(ended, Filter::Failed));
    }
}

#[test]
fn a_condition_on_one_entity_takes_no_default_filter() {
    assert_eq!(walk("r12/pr42[conflicted]")[0].filters, None);
}

#[test]
fn an_entity_takes_only_what_narrows_its_kind_and_its_owner_nothing() {
    let refusal = |text: &str| text.parse::<Query>().unwrap_err();
    assert!(matches!(refusal("s3:merged"), Refusal::Filter { .. }));
    assert!(matches!(refusal("r12:open"), Refusal::Filter { .. }));
    assert!(matches!(
        refusal("pr42:open[conflicted]"),
        Refusal::Mixed { .. }
    ));
    let owner = "s3:done/t2";
    assert_eq!(refusal(owner), Refusal::FilteredOwner(owner.into()));
}

#[test]
fn a_spelt_out_kind_is_answered_with_its_prefix() {
    let refusal = "r12/space:-done".parse::<Query>().unwrap_err();
    let right = "r12/s:-done".to_owned();
    assert!(
        matches!(refusal, Refusal::Spelling { right: ref given, .. } if *given == right),
        "{refusal}"
    );
}

#[test]
fn an_owned_item_stays_one_entity() {
    let item = crate::RepositoryItem {
        repository: Some(RepositoryNumber::new(12)),
        number: 42,
    };
    assert_eq!("r12/pr42".parse(), Ok(Query::One(Selector::Pr(item))));
}
