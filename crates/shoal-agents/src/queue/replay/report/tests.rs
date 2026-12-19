use super::*;

#[test]
fn stats_take_the_nearest_rank_of_each_percentile() {
    let stats = Stats::of((1..=10).rev().collect());

    assert_eq!(
        (stats.count, stats.p50, stats.p90, stats.max),
        (10, 6, 9, 10)
    );
}

#[test]
fn grouped_figures_summarize_all_values_and_each_kind_s() {
    let values = vec![
        (WaitKind::Job, 1.0),
        (WaitKind::Command, 3.0),
        (WaitKind::Job, 2.0),
    ];

    let grouped = Grouped::of(values, Ratios::of);

    let overall = grouped.overall.expect("values");
    assert_eq!((overall.count, overall.mean, overall.max), (3, 2.0, 3.0));
    assert_eq!(grouped.by_kind[&WaitKind::Job].mean, 1.5);
    assert_eq!(
        Grouped::of(Vec::new(), Ratios::of).render("Slowdown", "", Ratios::render),
        ""
    );
}

#[test]
fn room_sums_the_cpu_only_of_machines_with_one() {
    let with_cpu = Room {
        cpu: Some(5),
        memory: 10,
    };
    let without = Room {
        cpu: None,
        memory: 1,
    };

    assert_eq!(
        [with_cpu, without].into_iter().sum::<Room>(),
        Room {
            cpu: Some(5),
            memory: 11
        }
    );
    assert_eq!([without, without].into_iter().sum::<Room>().cpu, None);
}
