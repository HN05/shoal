use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
    time::Duration,
};

use shoal_core::test_support::stalls::HangGuard;

#[track_caller]
pub fn output(command: &mut Command) -> Output {
    output_within(command, super::HANG_GUARD)
}

#[track_caller]
pub fn output_within(command: &mut Command, limit: Duration) -> Output {
    match try_output_within(command, limit) {
        Ok(output) => output,
        Err(error) => panic!("{error}"),
    }
}

#[track_caller]
pub fn output_with_input(command: &mut Command, input: &[u8]) -> Output {
    match run(command, Some(input), super::HANG_GUARD) {
        Ok(output) => output,
        Err(error) => panic!("{error}"),
    }
}

pub fn try_output(command: &mut Command) -> io::Result<Output> {
    try_output_within(command, super::HANG_GUARD)
}

/// A process it started that keeps its output open keeps it running.
pub fn try_output_within(command: &mut Command, limit: Duration) -> io::Result<Output> {
    run(command, None, limit)
}

fn run(command: &mut Command, input: Option<&[u8]>, limit: Duration) -> io::Result<Output> {
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    feed(child.stdin.take(), input);
    let guard = HangGuard::start(limit);
    let (closing, closed) = mpsc::channel();
    let stdout = Pipe::drain(child.stdout.take(), closing.clone());
    let stderr = Pipe::drain(child.stderr.take(), closing);
    let status = ended(&mut child, &closed, &guard);
    let Some(status) = status else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "`{}` ran for over {limit:?}; stdout: {:?}; stderr: {:?}",
                described(command),
                String::from_utf8_lossy(&stdout.printed()),
                String::from_utf8_lossy(&stderr.printed()),
            ),
        ));
    };
    Ok(Output {
        status: status?,
        stdout: stdout.printed(),
        stderr: stderr.printed(),
    })
}

/// A thread of its own writes, so a child that never reads still meets the
/// deadline.
fn feed(stdin: Option<impl Write + Send + 'static>, input: Option<&[u8]>) {
    let (Some(mut stdin), Some(input)) = (stdin, input) else {
        return;
    };
    let input = input.to_vec();
    thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
}

/// Pipes close as the child exits, so only one whose descendants keep them
/// open, or that closes them before exiting, waits.
fn ended(
    child: &mut Child,
    closed: &mpsc::Receiver<()>,
    guard: &HangGuard,
) -> Option<io::Result<std::process::ExitStatus>> {
    let mut open = 2;
    while open > 0 {
        match closed.recv_timeout(guard.remaining()) {
            Ok(()) => open -= 1,
            Err(mpsc::RecvTimeoutError::Timeout) if !guard.expired() => {}
            Err(_) => return None,
        }
    }
    loop {
        if let Some(status) = child.try_wait().transpose() {
            return Some(status);
        }
        if guard.expired() {
            return None;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn described(command: &Command) -> String {
    std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(OsStr::to_string_lossy)
        .collect::<Vec<_>>()
        .join(" ")
}

struct Pipe {
    printed: Arc<Mutex<Vec<u8>>>,
}

impl Pipe {
    fn drain(pipe: Option<impl Read + Send + 'static>, closing: mpsc::Sender<()>) -> Self {
        let printed = Arc::<Mutex<Vec<u8>>>::default();
        let kept = Arc::clone(&printed);
        thread::spawn(move || {
            if let Some(mut pipe) = pipe {
                let mut buffer = [0; 4096];
                loop {
                    match pipe.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => kept
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .extend_from_slice(&buffer[..count]),
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            }
            let _ = closing.send(());
        });
        Self { printed }
    }

    fn printed(&self) -> Vec<u8> {
        let printed = self.printed.lock().unwrap_or_else(PoisonError::into_inner);
        printed.clone()
    }
}
