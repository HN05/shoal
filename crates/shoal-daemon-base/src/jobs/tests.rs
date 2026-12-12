use super::*;

/// A job's stop names the cause its runner's agent stop records, so the
/// rerun says what cut the job off.
#[test]
fn a_jobs_stop_names_the_cause_of_its_runners_stop() {
    for (stop, cause) in [
        (JobStop::Stop, EndCause::UserStop),
        (JobStop::Overrun, EndCause::JobRunFinished),
        (
            JobStop::Overload(Load::Cpu),
            EndCause::Pressure {
                load: Load::Cpu,
                reading: None,
            },
        ),
        (
            JobStop::Signal(SessionSignal::Terminate),
            EndCause::Signal(SessionEnd {
                signal: EndingSignal::Terminate,
                reached: SignalTarget::Wrapper,
            }),
        ),
    ] {
        assert_eq!(stop.cause(), cause, "{stop:?}");
    }
}
