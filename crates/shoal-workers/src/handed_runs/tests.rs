use super::{AfterRecording, Placement, Ties, after_recording};

#[test]
fn only_a_run_nothing_ties_to_its_caller_is_handed_to_a_runner() {
    assert_eq!(Placement::of(Ties::default()), Placement::Handed);
    let none = Ties::default();
    for ties in [
        Ties {
            attached: true,
            ..none
        },
        Ties {
            input: true,
            ..none
        },
        Ties {
            nested: true,
            ..none
        },
        Ties {
            non_unicode: true,
            ..none
        },
    ] {
        assert_eq!(Placement::of(ties), Placement::Attached, "{ties:?}");
    }
}

#[test]
fn a_runner_exits_once_its_report_or_its_result_file_holds_the_result() {
    assert_eq!(after_recording(true, true), AfterRecording::Exit);
    assert_eq!(after_recording(false, true), AfterRecording::Exit);
    assert_eq!(after_recording(true, false), AfterRecording::ExitUnreported);
    assert_eq!(after_recording(false, false), AfterRecording::Retry);
}
