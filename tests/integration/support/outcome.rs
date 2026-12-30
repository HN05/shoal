//! Assertions on how a command ended that show what it printed when it fails.

use std::{
    fmt::Display,
    process::{Child, Output},
};

use serde_json::Value;

use super::printed;

/// Its stdout and stderr show only where the child was spawned with them piped.
#[track_caller]
pub fn finished(operation: impl Display, child: Child) -> Output {
    let output = or_panic(
        (child.wait_with_output())
            .map_err(|error| format!("{operation} could not be read: {error}")),
    );
    or_panic(success(&operation, &output));
    output
}

#[track_caller]
pub fn finished_json(operation: impl Display, child: Child) -> Value {
    let output = finished(&operation, child);
    or_panic(decoded(&operation, &output))
}

#[track_caller]
pub fn succeeded_json(operation: impl Display, output: &Output) -> Value {
    or_panic(success(&operation, output).and_then(|()| decoded(&operation, output)))
}

/// What a command that must fail reports on stdout.
#[track_caller]
pub fn refused_json(operation: impl Display, output: &Output) -> Value {
    or_panic(refusal(&operation, output).and_then(|()| decoded(&operation, output)))
}

#[track_caller]
fn or_panic<T>(outcome: Result<T, String>) -> T {
    // A closure would report its own line instead of the caller's.
    match outcome {
        Ok(value) => value,
        Err(failure) => panic!("{failure}"),
    }
}

fn success(operation: &impl Display, output: &Output) -> Result<(), String> {
    if output.status.success() {
        return Ok(());
    }
    Err(format!("{operation} failed: {}", printed(output)))
}

fn refusal(operation: &impl Display, output: &Output) -> Result<(), String> {
    if output.status.success() {
        return Err(format!(
            "{operation} succeeded unexpectedly: {}",
            printed(output)
        ));
    }
    Ok(())
}

fn decoded(operation: &impl Display, output: &Output) -> Result<Value, String> {
    serde_json::from_slice(&output.stdout).map_err(|error| {
        format!(
            "{operation} printed invalid JSON ({error}): {}",
            printed(output)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::{home::Home, isolated};
    use serde_json::json;
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        process::Stdio,
    };

    fn child(home: &Home, script: &str) -> Child {
        isolated(home.path(), "sh")
            .args(["-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn output(home: &Home, script: &str) -> Output {
        child(home, script).wait_with_output().unwrap()
    }

    fn failure<T>(assertion: impl FnOnce() -> T) -> String {
        let Err(panic) = catch_unwind(AssertUnwindSafe(assertion)) else {
            panic!("the assertion passed");
        };
        *panic.downcast::<String>().unwrap()
    }

    #[test]
    fn a_failed_child_shows_its_operation_exit_and_stderr_before_its_empty_json() {
        let home = Home::new();
        let script = "echo 'daemon is stopping' >&2; exit 7";
        for shown in [
            failure(|| finished("first start", child(&home, script))),
            failure(|| finished_json("first start", child(&home, script))),
            failure(|| succeeded_json("first start", &output(&home, script))),
        ] {
            assert!(shown.starts_with("first start failed: "), "{shown}");
            assert!(shown.contains("exit status: 7"), "{shown}");
            assert!(shown.contains("daemon is stopping"), "{shown}");
            assert!(!shown.contains("invalid JSON"), "{shown}");
        }
    }

    #[test]
    fn a_killed_child_shows_its_signal_and_stdout() {
        let home = Home::new();
        let shown = failure(|| finished("export", child(&home, "echo halfway; kill -KILL $$")));
        assert!(shown.starts_with("export failed: signal: 9"), "{shown}");
        assert!(shown.contains("halfway"), "{shown}");
    }

    #[test]
    fn malformed_json_after_success_shows_the_parse_error_and_both_streams() {
        let home = Home::new();
        let script = "echo '{\"id\": oops'; echo 'a warning' >&2";
        for shown in [
            failure(|| finished_json("list", child(&home, script))),
            failure(|| succeeded_json("list", &output(&home, script))),
        ] {
            assert!(shown.starts_with("list printed invalid JSON ("), "{shown}");
            for part in ["line 1", "exit status: 0", "{\"id\": oops", "a warning"] {
                assert!(shown.contains(part), "{shown}");
            }
        }
    }

    #[test]
    fn a_successful_child_returns_what_it_printed() {
        let home = Home::new();
        let script = "echo '{\"id\": 1}'";
        assert_eq!(
            finished("list", child(&home, script)).stdout,
            b"{\"id\": 1}\n"
        );
        let listed = finished_json("list", child(&home, script));
        assert_eq!(listed, json!({"id": 1}));
        let listed = succeeded_json("list", &output(&home, script));
        assert_eq!(listed, json!({"id": 1}));
    }

    #[test]
    fn an_expected_refusal_returns_its_report_and_an_unexpected_success_fails() {
        let home = Home::new();
        let refused = refused_json(
            "acquire",
            &output(&home, "echo '{\"code\": \"busy\"}'; exit 2"),
        );
        assert_eq!(refused, json!({"code": "busy"}));
        let shown = failure(|| refused_json("acquire", &output(&home, "echo '{}'")));
        assert!(
            shown.starts_with("acquire succeeded unexpectedly: "),
            "{shown}"
        );
    }
}
