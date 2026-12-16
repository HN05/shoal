use super::*;
use crate::{FifoUse, Programs};

#[test]
fn a_curve_names_each_program_once_and_stores_each_step_as_an_array() {
    let curve = Curve::new(
        5,
        vec![
            Some(Step {
                memory: 100,
                millicores: Some(1500),
                concurrency: Some(8),
                programs: [("rustc".to_owned(), 3)].into(),
                fifo: FifoUse::Read,
            }),
            None,
            Some(Step {
                memory: 300,
                millicores: None,
                concurrency: None,
                programs: Programs::new(),
                fifo: FifoUse::Unknown,
            }),
        ],
    );
    let json = serde_json::to_string(&curve).unwrap();
    assert_eq!(
        json,
        r#"{"step_seconds":5,"programs":["rustc"],"steps":[[100,1500,8,[[0,3]],"read"],null,[300,null,null,[],"unknown"]]}"#
    );
    assert_eq!(serde_json::from_str::<Curve>(&json).unwrap(), curve);
}

#[test]
fn a_curve_whose_step_names_no_program_it_lists_is_refused() {
    let json =
        r#"{"step_seconds":5,"programs":["rustc"],"steps":[[100,null,null,[[1,3]],"unknown"]]}"#;
    assert!(serde_json::from_str::<Curve>(json).is_err());
}

/// A step of `memory` bytes run at `concurrency`, which showed `fifo`.
fn step(memory: u64, concurrency: Option<u32>, fifo: FifoUse) -> Option<Step> {
    Some(Step {
        memory,
        millicores: None,
        concurrency,
        programs: Programs::new(),
        fifo,
    })
}

#[test]
fn a_job_costs_the_most_a_step_held_shared_among_its_jobs() {
    let curve = Curve::new(
        5,
        vec![
            step(900, Some(1), FifoUse::Ignored),
            None,
            step(4000, Some(8), FifoUse::Unknown),
        ],
    );
    assert_eq!(curve.most_per_job(), Some(900));
    assert_eq!(curve.fifo_use(), FifoUse::Ignored);
}

#[test]
fn a_curve_without_concurrency_says_nothing_of_its_jobs() {
    let curve = Curve::new(5, vec![step(900, None, FifoUse::Unknown)]);
    assert_eq!(curve.most_per_job(), None);
    assert_eq!(curve.fifo_use(), FifoUse::Unknown);
}
