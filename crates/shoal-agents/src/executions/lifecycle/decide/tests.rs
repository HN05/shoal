use super::*;
use ExecutionState::{Finished, Running, Stopping, StoppingSurvivors, Unknown, Verifying};

#[test]
fn a_stop_records_its_request_while_the_command_runs_or_already_stops() {
    assert_eq!(stop(Some(Running)), Stop::Record);
    assert_eq!(stop(Some(Stopping)), Stop::Record);
}

#[test]
fn a_stop_of_an_exited_execution_waits_for_its_end() {
    for phase in [Finished, StoppingSurvivors, Verifying] {
        assert_eq!(stop(Some(phase)), Stop::AwaitEnd, "{phase}");
    }
}

#[test]
fn a_stop_reaches_no_unknown_or_forgotten_execution() {
    assert_eq!(stop(Some(Unknown)), Stop::Nothing);
    assert_eq!(stop(None), Stop::Nothing);
}

#[test]
fn a_reattaching_wrapper_resumes_a_recorded_stop() {
    assert_eq!(reattached(true), Stopping);
    assert_eq!(reattached(false), Running);
}

#[test]
fn each_completion_step_follows_only_the_phases_before_it() {
    assert_eq!(completion_sources(Finished), Some(&[Running, Stopping][..]));
    assert_eq!(completion_sources(StoppingSurvivors), Some(&[Finished][..]));
    let verifying = completion_sources(Verifying).unwrap();
    assert!(!verifying.contains(&Verifying), "{verifying:?}");
    for phase in [Running, Stopping, Unknown] {
        assert_eq!(completion_sources(phase), None, "{phase}");
    }
}
