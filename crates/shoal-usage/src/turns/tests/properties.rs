use proptest::{collection::vec, prelude::*};
use shoal_core::test_support::properties::config;

use super::*;

/// A record of execution `e<execution>`'s session `s<session>` that its
/// main agent, or else a subagent, made in `turn`.
#[derive(Debug, Clone)]
struct Planned {
    execution: u8,
    session: u8,
    main: bool,
    turn: u32,
    tokens: Tokens,
}

fn planned() -> impl Strategy<Value = Planned> {
    let tokens = (0u64..50, 0u64..500, 0u64..50, 0u64..50, 0u64..50).prop_map(
        |(uncached, cache_read, cache_write_5m, cache_write_1h, output)| Tokens {
            uncached,
            cache_read,
            cache_write_5m,
            cache_write_1h,
            output,
            reasoning: 0,
        },
    );
    (0u8..3, 0u8..2, any::<bool>(), 0u32..4, tokens).prop_map(
        |(execution, session, main, turn, tokens)| Planned {
            execution,
            session,
            main,
            turn,
            tokens,
        },
    )
}

fn recorded(planned: &[Planned]) -> Vec<Recorded> {
    (planned.iter().zip(1i64..))
        .map(|(planned, sequence)| {
            let agent = match planned.main {
                true => Agent::Main,
                false => subagent(),
            };
            let mut record = record(
                sequence,
                &format!("e{}", planned.execution),
                agent,
                planned.turn,
                planned.tokens,
            );
            record.usage.session = AgentSessionId::from(format!("s{}", planned.session));
            record
        })
        .collect()
}

/// The records of `records` that answer the turn of `main`, a main
/// agent's record.
fn answering<'a>(records: &'a [Recorded], main: &Recorded) -> Vec<&'a Recorded> {
    let key = (&main.usage.execution, &main.usage.session, main.usage.turn);
    (records.iter())
        .filter(|record| {
            (
                &record.usage.execution,
                &record.usage.session,
                record.usage.turn,
            ) == key
        })
        .collect()
}

/// How many responses `turn` sums.
fn responses(turn: &Turn) -> usize {
    usize::try_from(turn.responses).unwrap_or(usize::MAX)
}

fn sum(records: &[&Recorded]) -> Tokens {
    (records.iter()).fold(Tokens::default(), |sum, record| {
        sum.plus(record.usage.tokens)
    })
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn the_latest_turn_sums_every_record_that_answers_the_newest_main_agents_turn(
        planned in vec(planned(), 0..40),
    ) {
        let records = recorded(&planned);
        let newest = records.iter().rev().find(|record| record.usage.agent == Agent::Main);
        let expected = newest.map(|newest| {
            let answering = answering(&records, newest);
            (newest.usage.turn, answering.len(), sum(&answering))
        });
        let turn = latest(&records);
        let derived = (turn.as_ref())
            .map(|turn| (Some(turn.number), responses(turn), turn.tokens));
        prop_assert_eq!(derived, expected);
    }

    #[test]
    fn an_executions_first_turn_ignores_every_other_execution(
        planned in vec(planned(), 0..40),
    ) {
        let records = recorded(&planned);
        let every: HashSet<ExecutionId> =
            (0..3).map(|execution| ExecutionId::from(format!("e{execution}"))).collect();
        let firsts = first_turns(&records, &every);
        for execution in &every {
            let own: Vec<Recorded> = (records.iter())
                .filter(|record| record.usage.execution == *execution)
                .cloned()
                .collect();
            let alone = first_turns(&own, &HashSet::from([execution.clone()]));
            prop_assert_eq!(firsts.get(execution), alone.get(execution));
        }
    }

    #[test]
    fn a_first_turn_starts_at_its_main_agents_first_record_and_sums_its_answers(
        planned in vec(planned(), 0..40),
    ) {
        let records = recorded(&planned);
        let every: HashSet<ExecutionId> =
            (0..3).map(|execution| ExecutionId::from(format!("e{execution}"))).collect();
        let firsts = first_turns(&records, &every);
        for execution in &every {
            let first_main = records.iter().find(|record| {
                record.usage.execution == *execution && record.usage.agent == Agent::Main
            });
            let expected = first_main.map(|main| {
                let answering = answering(&records, main);
                (main.sequence, answering.len(), sum(&answering))
            });
            let derived = (firsts.get(execution))
                .map(|first| (first.sequence, responses(&first.turn), first.turn.tokens));
            prop_assert_eq!(derived, expected);
        }
    }
}
