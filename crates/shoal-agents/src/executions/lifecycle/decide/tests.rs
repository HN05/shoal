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

#[test]
fn a_saving_stop_ends_the_agent_only_once_it_was_saved() {
    assert!(ends_for_stop(AskedStop::Saving, true));
    // The command had already exited, so the wrapper ignored the stop.
    assert!(!ends_for_stop(AskedStop::Saving, false));
}

#[test]
fn a_stop_that_saves_nothing_ends_the_agent() {
    assert!(ends_for_stop(AskedStop::NotSaving, false));
}

#[test]
fn an_unasked_exit_ends_the_agent_only_once_the_wrapper_saved_it() {
    // The wrapper paused as its own session ended.
    assert!(ends_for_stop(AskedStop::None, true));
    assert!(!ends_for_stop(AskedStop::None, false));
}
