use proptest::prelude::*;

use super::*;

fn parse(json: &str) -> ContainerUsage {
    usage(&serde_json::from_str(json).unwrap())
}

#[test]
fn a_docker_sample_counts_cpu_between_its_readings_and_memory_without_cache() {
    // Docker 27 on cgroup v2: 0.5 s of CPU over 1 s of 8 cores.
    let docker = r#"{
        "read": "2026-12-03T10:00:01.5Z", "preread": "2026-12-03T10:00:00.5Z",
        "pids_stats": {"current": 12, "limit": 18446744073709551615},
        "num_procs": 0, "storage_stats": {},
        "cpu_stats": {
            "cpu_usage": {"total_usage": 2500000000, "usage_in_kernelmode": 500000000,
                          "usage_in_usermode": 2000000000},
            "system_cpu_usage": 100000000000000, "online_cpus": 8,
            "throttling_data": {"periods": 0, "throttled_periods": 0, "throttled_time": 0}
        },
        "precpu_stats": {
            "cpu_usage": {"total_usage": 2000000000, "usage_in_kernelmode": 400000000,
                          "usage_in_usermode": 1600000000},
            "system_cpu_usage": 99992000000000, "online_cpus": 8,
            "throttling_data": {"periods": 0, "throttled_periods": 0, "throttled_time": 0}
        },
        "memory_stats": {
            "usage": 157286400,
            "stats": {"active_anon": 98304000, "active_file": 4096, "anon": 100000000,
                      "file": 57344000, "inactive_anon": 0, "inactive_file": 52428800},
            "limit": 8124866560
        },
        "name": "/shoal-w-db-1", "id": "aaaa1111"
    }"#;
    assert_eq!(
        parse(docker),
        ContainerUsage {
            cpu_percent: 50.0,
            memory_bytes: 100 << 20,
            outlasting_bytes: 4096,
        }
    );
}

#[test]
fn a_podman_sample_counts_its_cores_and_reads_null_as_nothing() {
    // Podman 5's compat API: no memory counters, and a first reading
    // without its cores.
    let podman = r#"{
        "read": "2026-12-03T10:00:00.6Z", "preread": "2026-12-03T10:00:00.5Z",
        "pids_stats": {"current": 3},
        "cpu_stats": {
            "cpu_usage": {"total_usage": 1300000000, "percpu_usage": [1, 2, 3, 4],
                          "usage_in_kernelmode": 300000000, "usage_in_usermode": 1000000000},
            "system_cpu_usage": 5000400000000, "online_cpus": 4,
            "throttling_data": {"periods": 0, "throttled_periods": 0, "throttled_time": 0}
        },
        "precpu_stats": {
            "cpu_usage": {"total_usage": 1290000000, "percpu_usage": null,
                          "usage_in_kernelmode": 290000000, "usage_in_usermode": 1000000000},
            "system_cpu_usage": 5000000000000, "online_cpus": 0,
            "throttling_data": {"periods": 0, "throttled_periods": 0, "throttled_time": 0}
        },
        "memory_stats": {"usage": 2500000, "max_usage": 3000000, "stats": null, "limit": 8000000000},
        "name": "db", "Id": "aaaa1111"
    }"#;
    assert_eq!(
        parse(podman),
        ContainerUsage {
            cpu_percent: 10.0,
            memory_bytes: 2_500_000,
            outlasting_bytes: 0,
        }
    );
}

#[test]
fn cgroup_v1_counts_the_cores_it_lists_and_its_total_inactive_cache() {
    let v1 = r#"{
        "cpu_stats": {"cpu_usage": {"total_usage": 350, "percpu_usage": [150, 200]},
                      "system_cpu_usage": 2000},
        "precpu_stats": {"cpu_usage": {"total_usage": 100}, "system_cpu_usage": 1000},
        "memory_stats": {"usage": 1000, "stats": {"total_inactive_file": 300, "inactive_file": 100}}
    }"#;
    assert_eq!(
        parse(v1),
        ContainerUsage {
            cpu_percent: 50.0,
            memory_bytes: 700,
            outlasting_bytes: 0,
        }
    );
}

#[test]
fn a_cache_at_least_its_usage_is_not_taken_off() {
    let cache = r#"{"memory_stats": {"usage": 1000, "stats": {"total_inactive_file": 1000, "inactive_file": 400}}}"#;
    assert_eq!(parse(cache).memory_bytes, 600);
    let all = r#"{"memory_stats": {"usage": 1000, "stats": {"inactive_file": 1000}}}"#;
    assert_eq!(parse(all).memory_bytes, 1000);
}

#[test]
fn a_sample_without_a_cpu_delta_uses_no_cpu() {
    // A stopped container's sample, or Docker's first, holds no readings.
    assert_eq!(parse("{}"), ContainerUsage::default());
    let still = r#"{
        "cpu_stats": {"cpu_usage": {"total_usage": 100}, "system_cpu_usage": 2000, "online_cpus": 2},
        "precpu_stats": {"cpu_usage": {"total_usage": 100}, "system_cpu_usage": 1000}
    }"#;
    assert_eq!(parse(still).cpu_percent, 0.0);
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn usage_never_exceeds_what_the_sample_counts(
        before in (0u64..1 << 40, 0u64..1 << 50),
        added in (0u64..1 << 40, 1u64..1 << 50),
        cores in 1u32..256,
        memory in 0u64..1 << 40,
        inactive in proptest::option::of(0u64..1 << 41),
    ) {
        let reading = |container, system| Cpu {
            cpu_usage: CpuUsage { total_usage: container, percpu_usage: Vec::new() },
            system_cpu_usage: system,
            online_cpus: cores,
        };
        // A container's share of the host's time is at most all of it.
        let container = added.0.min(added.1);
        let sample = Sample {
            precpu_stats: reading(before.0, before.1),
            cpu_stats: reading(before.0 + container, before.1 + added.1),
            memory_stats: Memory {
                usage: memory,
                stats: inactive.map(|bytes| ("inactive_file".to_owned(), bytes)).into_iter().collect(),
            },
        };
        let usage = usage(&sample);
        prop_assert!((0.0..=f64::from(cores) * 100.0).contains(&usage.cpu_percent));
        prop_assert!(usage.memory_bytes <= memory);
    }
}

#[test]
fn a_cgroup_v1_sample_counts_what_the_container_swapped_out() {
    let sample: Sample = serde_json::from_str(
        r#"{"memory_stats": {"usage": 3145728,
            "stats": {"total_inactive_file": 1048576, "total_swap": 4194304}}}"#,
    )
    .unwrap();
    assert!(sample.reports_swap());
    assert_eq!(usage(&sample).memory_bytes, (2 << 20) + (4 << 20));
    let v2: Sample = serde_json::from_str(r#"{"memory_stats": {"usage": 1024}}"#).unwrap();
    assert!(!v2.reports_swap());
}
