use super::*;

#[test]
fn only_a_configured_command_says_apart_whether_it_has_arguments() {
    let named = CommandKey::Named("test".into());
    let argv = CommandKey::Argv(vec!["cargo".into(), "test".into()]);
    let configured = |forwarded_arguments| Configured {
        definition: vec!["cargo".into(), "test".into()],
        forwarded_arguments,
    };

    assert_eq!(named.arguments(Some(&configured(true))), Some(true));
    assert_eq!(named.arguments(Some(&configured(false))), Some(false));
    assert_eq!(named.arguments(None), None);
    assert_eq!(argv.arguments(None), None);
}

#[test]
fn a_command_key_records_its_name_or_its_arguments() {
    let named = CommandKey::Named("test".into());
    let argv = CommandKey::Argv(vec!["cargo".into(), "test".into()]);
    assert_eq!(
        serde_json::to_string(&named).unwrap(),
        r#"{"named":"test"}"#
    );
    assert_eq!(
        serde_json::to_string(&argv).unwrap(),
        r#"{"argv":["cargo","test"]}"#
    );
    assert_eq!(named.to_string(), "test");
    assert_eq!(argv.to_string(), "cargo test");
}

#[test]
fn a_command_s_family_is_its_words_before_the_first_option() {
    let family = |words: &[&str]| {
        let key = CommandKey::Argv(words.iter().map(|&word| word.into()).collect());
        key.family().map(|family| family.join(" "))
    };
    let nextest = family(&["cargo", "nextest", "run", "-E", "test(x)", "more"]);
    assert_eq!(nextest.as_deref(), Some("cargo nextest run"));
    assert_eq!(family(&["cargo", "build"]).as_deref(), Some("cargo build"));
    assert_eq!(CommandKey::Named("test".into()).family(), None);
}

#[test]
fn a_run_s_end_with_the_largest_curve_fits_a_frame() {
    use shoal_curves::{
        Cpu, MAX_PROGRAM_NAME, MAX_PROGRAMS, MAX_STEP_PROGRAMS, MAX_STEPS, READ_STEP, Reading,
        Recording,
    };
    let mut recording = Recording::new(READ_STEP);
    for step in 0..MAX_STEPS as u32 {
        // More programs than a step keeps, each with a name longer than it
        // keeps, from more programs than a curve names.
        let programs = (0..MAX_STEP_PROGRAMS + 2).map(|n| {
            let program = (step as usize + n) % (MAX_PROGRAMS + 1);
            let name = format!("{program:03}-{}", "x".repeat(MAX_PROGRAM_NAME));
            (name, u32::MAX)
        });
        recording.record(Reading {
            at: READ_STEP * step,
            memory: u64::MAX,
            cpu: Some(Cpu::Cores(1e12)),
            concurrency: Some(u32::MAX),
            programs: programs.collect(),
            fifo: shoal_curves::FifoUse::Ignored,
        });
    }
    let curve = recording.curve();
    assert_eq!(curve.steps().len(), MAX_STEPS);
    let ran = RunReport::Ran {
        report: shoal_ids::report_ids::ReportId::generate(),
        peak: ByteCount(u64::MAX),
        duration_ms: u64::MAX,
        end: RunEnd::Stopped,
        succeeded: false,
        oom_killed: true,
        curve,
    };
    let framed = crate::protocol::frame(&ran);
    assert!(framed.is_ok(), "{:?}", framed.err());
}

#[test]
fn a_build_runs_a_job_for_each_held_token_and_one_without() {
    let tokens = Tokens {
        granted: 0,
        circulating: 5,
        idle: 2,
    };
    assert_eq!(tokens.jobs(), 4);
}

#[test]
fn a_held_token_shows_the_fifo_read_and_an_idle_one_ignored() {
    let tokens = |circulating, idle| Tokens {
        granted: circulating,
        circulating,
        idle,
    };
    use shoal_curves::FifoUse::{Ignored, Read, Unknown};
    assert_eq!(tokens(2, 1).fifo_use(), Read);
    assert_eq!(tokens(1, 1).fifo_use(), Ignored);
    assert_eq!(tokens(0, 0).fifo_use(), Unknown);
}

#[test]
fn each_rerun_after_a_stop_names_its_request_s_first_run() {
    let run = |id: &str| Some(ExecutionId::from(id));
    let second = AdmitAs::New.rerun_after(run("e1"));
    let third = second.rerun_after(run("e2"));
    assert_eq!(
        third,
        AdmitAs::AfterStop {
            stopped: run("e2"),
            first_run: run("e1"),
        }
    );
    assert_eq!(third.rerun_after(run("e3")).first_run(), run("e1").as_ref());
    let reconnected = AdmitAs::Running {
        execution: "e4".into(),
        jobs_at_start: None,
        so_far: None,
        first_run: run("e1"),
    };
    assert_eq!(
        reconnected.rerun_after(run("e4")).first_run(),
        run("e1").as_ref()
    );
    let unknown = AdmitAs::New.rerun_after(None);
    assert_eq!(unknown.first_run(), None);
}
