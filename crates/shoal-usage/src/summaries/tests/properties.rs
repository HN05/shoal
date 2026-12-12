use std::collections::BTreeMap;

use proptest::{collection::vec, prelude::*};
use shoal_core::test_support::properties::config;

use super::*;

/// A record within a few hours, of one of a few modes and models.
fn planned() -> impl Strategy<Value = Made> {
    let tokens = (0u64..500, 0u64..5_000, 0u64..50, 0u64..50, 0u64..200).prop_map(
        |(uncached, cache_read, cache_write_5m, cache_write_1h, output)| Tokens {
            uncached,
            cache_read,
            cache_write_5m,
            cache_write_1h,
            output,
            reasoning: output / 2,
        },
    );
    let modes = prop::sample::select(vec!["worker", "chat"]);
    let models = prop::sample::select(vec![None, Some("claude-opus-5-5")]);
    (0i64..4 * 3_600, modes, models, tokens).prop_map(|(second, mode, model, tokens)| {
        let usage = Usage {
            mode: mode.to_owned(),
            model: model.map(str::to_owned),
            tokens,
            ..samples()[0].clone()
        };
        made(1_797_001_200 + second, &usage)
    })
}

/// Where the records split into writes.
fn cuts() -> impl Strategy<Value = Vec<usize>> {
    vec(0usize..40, 0..6)
}

/// The summaries of `made` counted write by write, each write ending at a
/// cut, each adding to the summaries the earlier ones kept.
fn counted_in_writes(made: &[Made], cuts: &[usize]) -> BTreeMap<Group, Summary> {
    let mut ends: Vec<usize> = (cuts.iter())
        .map(|cut| cut % (made.len() + 1))
        .chain([made.len()])
        .collect();
    ends.sort_unstable();
    let mut kept = BTreeMap::new();
    let mut start = 0;
    for end in ends {
        let lookup = |group: &Group| kept.get(group).cloned();
        let changed = counted(lookup, &made[start..end]);
        kept.extend(
            changed
                .into_iter()
                .map(|summary| (summary.group.clone(), summary)),
        );
        start = end;
    }
    kept
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn summaries_do_not_depend_on_how_records_split_into_writes(
        made in vec(planned(), 0..40),
        cuts in cuts(),
    ) {
        let whole: BTreeMap<Group, Summary> = (counted(|_| None, &made).into_iter())
            .map(|summary| (summary.group.clone(), summary))
            .collect();
        prop_assert_eq!(counted_in_writes(&made, &cuts), whole);
    }

    #[test]
    fn each_record_counts_in_the_summary_of_its_hour_and_group(made in vec(planned(), 0..40)) {
        let summaries = counted(|_| None, &made);
        let responses: u64 = summaries.iter().map(|summary| summary.responses).sum();
        prop_assert_eq!(responses, made.len() as u64);
        for summary in &summaries {
            let members: Vec<&Made> = (made.iter())
                .filter(|made| Group::of(made) == summary.group)
                .collect();
            let tokens = (members.iter())
                .fold(Tokens::default(), |sum, made| sum.plus(made.usage.tokens));
            prop_assert_eq!(summary.responses, members.len() as u64);
            prop_assert_eq!(summary.tokens, tokens);
            for member in members {
                let into = member.at.seconds() - summary.group.hour.seconds();
                prop_assert!((0..3_600).contains(&into), "{into}");
            }
        }
    }
}
