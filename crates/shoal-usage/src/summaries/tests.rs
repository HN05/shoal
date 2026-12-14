use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use shoal_protocol::usage::{AccountHash, Login};

use super::*;
use crate::{entries::append, record::tests::samples};

mod properties;

const SCHEMAS: shoal_store::schema::Schemas = &[&crate::SCHEMA];

pub(crate) fn summaries() -> Vec<Summary> {
    vec![
        Summary {
            group: Group {
                hour: UnixTime::from_seconds(1_796_997_600),
                origin: Some("https://git.example.com/team/app.git".to_owned()),
                mode: "worker".to_owned(),
                tool: Tool {
                    name: "claude".to_owned(),
                    version: Some("2.3.1".to_owned()),
                },
                model: Some("claude-opus-5-5".to_owned()),
                account: Some(Account {
                    hash: AccountHash::of("dev@example.com"),
                    login: Login::Subscription,
                }),
            },
            responses: 214,
            tokens: Tokens {
                uncached: 1_840,
                cache_read: 8_912_005,
                cache_write_5m: 120_480,
                cache_write_1h: 640_200,
                output: 96_311,
                reasoning: 12_004,
            },
        },
        Summary {
            group: Group {
                hour: UnixTime::from_seconds(1_797_001_200),
                origin: None,
                mode: "chat".to_owned(),
                tool: Tool {
                    name: "codex".to_owned(),
                    version: None,
                },
                model: None,
                account: Some(Account {
                    hash: AccountHash::of("key"),
                    login: Login::ApiKey,
                }),
            },
            responses: 3,
            tokens: Tokens::default(),
        },
        Summary {
            group: Group {
                hour: UnixTime::from_seconds(1_797_001_200),
                origin: Some("https://git.example.com/team/app.git".to_owned()),
                mode: "review".to_owned(),
                tool: Tool {
                    name: "claude".to_owned(),
                    version: None,
                },
                model: Some("claude-sonnet-5-5".to_owned()),
                account: Some(Account {
                    hash: AccountHash::of("sk-proxy"),
                    login: Login::Gateway,
                }),
            },
            responses: 1,
            tokens: Tokens {
                uncached: 1_200,
                output: 80,
                ..Tokens::default()
            },
        },
        Summary {
            group: Group {
                hour: UnixTime::from_seconds(1_797_004_800),
                origin: None,
                mode: "worker".to_owned(),
                tool: Tool {
                    name: "claude".to_owned(),
                    version: None,
                },
                model: Some("claude-opus-5-5".to_owned()),
                account: None,
            },
            responses: 12,
            tokens: Tokens {
                uncached: 30,
                cache_read: 402_118,
                cache_write_5m: 0,
                cache_write_1h: 22_410,
                output: 5_902,
                reasoning: 0,
            },
        },
    ]
}

fn made(second: i64, usage: &Usage) -> Made {
    Made {
        at: UnixTime::from_seconds(second),
        usage: usage.clone(),
    }
}

fn summary_of(made: &[Made]) -> Summary {
    let mut summaries = counted(|_| None, made);
    assert_eq!(summaries.len(), 1, "{summaries:?}");
    summaries.remove(0)
}

#[test]
fn an_hour_starts_on_a_whole_hour_of_utc() {
    let hour = UnixTime::from_seconds(1_797_001_200);
    assert_eq!(hour_of(hour), hour);
    assert_eq!(hour_of(UnixTime::from_seconds(1_797_004_799)), hour);
    assert_eq!(
        hour_of(UnixTime::from_seconds(1_797_004_800)),
        UnixTime::from_seconds(1_797_004_800)
    );
}

#[test]
fn records_of_one_hour_and_group_add_up() {
    let usage = &samples()[0];
    let summary = summary_of(&[made(1_797_001_200, usage), made(1_797_004_799, usage)]);
    assert_eq!(summary.group.hour, UnixTime::from_seconds(1_797_001_200));
    assert_eq!(summary.responses, 2);
    assert_eq!(summary.tokens, usage.tokens.plus(usage.tokens));
}

#[test]
fn each_dimension_and_hour_parts_the_records() {
    let usage = samples()[0].clone();
    let others = [
        Usage {
            origin: None,
            ..usage.clone()
        },
        Usage {
            mode: "review".to_owned(),
            ..usage.clone()
        },
        Usage {
            tool: Tool {
                name: "codex".to_owned(),
                version: None,
            },
            ..usage.clone()
        },
        Usage {
            model: Some("claude-sonnet-5-5".to_owned()),
            ..usage.clone()
        },
        Usage {
            account: None,
            ..usage.clone()
        },
    ];
    let mut made: Vec<Made> = (others.iter())
        .map(|other| self::made(1_797_001_200, other))
        .collect();
    made.push(self::made(1_797_001_200, &usage));
    made.push(self::made(1_797_004_800, &usage));
    let summaries = counted(|_| None, &made);
    assert_eq!(summaries.len(), made.len(), "{summaries:?}");
}

#[test]
fn records_add_to_the_summary_kept() {
    let usage = &samples()[0];
    let kept = summary_of(&[made(1_797_001_200, usage)]);
    let summaries = counted(|_| Some(kept.clone()), &[made(1_797_001_300, usage)]);
    assert_eq!(
        summaries,
        [summary_of(&vec![made(1_797_001_200, usage); 2])]
    );
}

#[test]
fn an_absent_value_and_an_empty_one_are_two_groups() {
    let usage = &samples()[0];
    let empty = Usage {
        origin: Some(String::new()),
        ..usage.clone()
    };
    let absent = Usage {
        origin: None,
        ..usage.clone()
    };
    let groups = [
        Group::of(&made(1_797_001_200, &empty)),
        Group::of(&made(1_797_001_200, &absent)),
    ];
    assert_ne!(groups[0].key(), groups[1].key());
}

fn usage_with(output: u64, mode: &str) -> Usage {
    Usage {
        mode: mode.to_owned(),
        tokens: Tokens {
            output,
            ..Tokens::default()
        },
        ..samples()[0].clone()
    }
}

fn kept(tx: &Write<'_>) -> Vec<Summary> {
    tx.state().all::<SummaryKind>().cloned().collect()
}

/// The summaries counted at once from every usage record the log holds.
fn rebuilt(tx: &Write<'_>) -> Result<Vec<Summary>> {
    tx.remove(&CountedWriter::new(), &counted_key());
    catch_up(tx)?;
    Ok(kept(tx))
}

#[test]
fn a_catch_up_counts_each_record_once() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(SCHEMAS)?;
    let tx = shoal_store::test_support::write_with(&mut db, SCHEMAS)?;
    let space = SpaceId::from("space");
    append(
        &tx,
        &space,
        &[made(1_797_001_200, &usage_with(5, "worker"))],
    )?;
    catch_up(&tx)?;
    catch_up(&tx)?;
    append(
        &tx,
        &space,
        &[made(1_797_001_300, &usage_with(7, "worker"))],
    )?;
    catch_up(&tx)?;
    let summaries = kept(&tx);
    assert_eq!(summaries.len(), 1, "{summaries:?}");
    assert_eq!(
        (summaries[0].responses, summaries[0].tokens.output),
        (2, 12)
    );
    Ok(())
}

#[test]
fn a_catch_up_counts_records_past_one_page() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(SCHEMAS)?;
    let tx = shoal_store::test_support::write_with(&mut db, SCHEMAS)?;
    let count = u64::from(PAGE) + 1;
    let made: Vec<Made> = (0..count)
        .map(|_| made(1_797_001_200, &usage_with(1, "worker")))
        .collect();
    append(&tx, &SpaceId::from("space"), &made)?;
    assert_eq!(catch_up_page(&tx)?, Caught::Behind);
    assert_eq!(catch_up_page(&tx)?, Caught::Up);
    let summaries = kept(&tx);
    assert_eq!(summaries.len(), 1, "{summaries:?}");
    assert_eq!(
        (summaries[0].responses, summaries[0].tokens.output),
        (count, count)
    );
    Ok(())
}

#[test]
fn a_rebuild_matches_the_summaries_counted_write_by_write() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(SCHEMAS)?;
    let tx = shoal_store::test_support::write_with(&mut db, SCHEMAS)?;
    let writes = [
        vec![
            (
                SpaceId::from("a"),
                made(1_797_001_200, &usage_with(3, "worker")),
            ),
            (
                SpaceId::from("b"),
                made(1_797_001_210, &usage_with(4, "chat")),
            ),
        ],
        vec![(
            SpaceId::from("a"),
            made(1_797_004_800, &usage_with(5, "worker")),
        )],
        vec![
            (
                SpaceId::from("b"),
                made(1_797_001_220, &usage_with(6, "chat")),
            ),
            (
                SpaceId::from("a"),
                made(1_797_004_900, &usage_with(7, "worker")),
            ),
        ],
    ];
    for write in writes {
        for (space, made) in write {
            append(&tx, &space, &[made])?;
        }
        catch_up(&tx)?;
    }
    let counted = kept(&tx);
    assert_eq!(counted.len(), 3, "{counted:?}");
    assert_eq!(rebuilt(&tx)?, counted);
    Ok(())
}

#[test]
fn without_a_record_of_what_they_count_the_summaries_start_over() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(SCHEMAS)?;
    let tx = shoal_store::test_support::write_with(&mut db, SCHEMAS)?;
    let usage = usage_with(5, "worker");
    let stale = Summary {
        responses: 40,
        ..summary_of(&[made(1_700_000_000, &usage)])
    };
    tx.put(&SummaryWriter::new(), stale);
    append(&tx, &SpaceId::from("space"), &[made(1_797_001_200, &usage)])?;
    catch_up(&tx)?;
    assert_eq!(kept(&tx), [summary_of(&[made(1_797_001_200, &usage)])]);
    Ok(())
}
