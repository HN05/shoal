//! Shared semantic terminal styles. Keep styling at presentation sites: records,
//! JSON, shell scripts, and child-process output must never acquire ANSI codes.
use std::{
    ffi::{OsStr, OsString},
    fmt::Display,
    io::{self, IsTerminal},
    sync::OnceLock,
};

use crate::client::output::error::{CommandError, ErrorDetail};
use crate::{
    following::Failed,
    forge::{activity::status::ReviewState, ci::check_state::CheckState},
    item_text::{self, Mark},
    protocol::{ErrorCode, RemoteError},
    refusal::Reason,
    state::{ExecutionState, WorkspaceState},
};
use shoal_protocol::{
    approvals::{DecisionStatus, Undecided},
    sim::SimulatorState,
};
use shoal_workers::execution::SetupVerificationFailure;

/// What the inherited environment says about the terminal, kept at startup.
static TERMINAL: OnceLock<TerminalEnvironment> = OnceLock::new();

#[derive(Default)]
struct TerminalEnvironment {
    term: Option<OsString>,
    no_color: Option<OsString>,
    /// The first locale variable set, which decides the character set.
    locale: Option<OsString>,
}

/// Keep what `env`, the environment this process inherited, says about its
/// terminal: its type, whether colour is off and its locale. The first call
/// decides; a process that kept nothing styles nothing.
pub fn keep_terminal(env: &crate::env::Environment) {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(|name| env.var_os(name))
        .find(|value| !value.is_empty())
        .map(OsStr::to_owned);
    let _ = TERMINAL.set(TerminalEnvironment {
        term: env.var_os("TERM").map(OsStr::to_owned),
        no_color: env.var_os("NO_COLOR").map(OsStr::to_owned),
        locale,
    });
}

fn terminal() -> &'static TerminalEnvironment {
    TERMINAL.get_or_init(TerminalEnvironment::default)
}

/// The terminal type the process inherited, as [`keep_terminal`] kept it.
pub fn term() -> Option<&'static OsStr> {
    terminal().term.as_deref()
}

/// The width text rows printed to stdout should fit: the terminal's, and
/// none for JSON or output that is not a terminal.
pub fn stdout_width(json: bool) -> Option<usize> {
    if json {
        return None;
    }
    shoal_core::execution::terminal_width(io::stdout())
}

/// Whether text printed to stdout may use emoji: a terminal, not JSON, in a
/// UTF-8 locale and not one known to lack emoji.
pub fn stdout_shows_emoji(json: bool) -> bool {
    shows_emoji(
        io::stdout().is_terminal() && !json,
        term(),
        terminal().locale.as_deref(),
    )
}

/// The first locale variable set decides the character set, as in libc; the
/// Linux console and dumb terminals have no emoji glyphs.
fn shows_emoji(terminal: bool, term: Option<&OsStr>, locale: Option<&OsStr>) -> bool {
    let utf8 = locale.is_some_and(|locale| {
        let locale = locale.to_string_lossy().to_ascii_lowercase();
        locale.contains("utf-8") || locale.contains("utf8")
    });
    terminal && utf8 && !term.is_some_and(|term| term == "dumb" || term == "linux")
}

#[derive(Clone, Copy)]
pub enum Style {
    Heading,
    Success,
    Warning,
    Error,
    Muted,
    /// Something waits for the user.
    Attention,
    /// Something runs without saying what it does.
    Active,
    /// An agent waits for a turn.
    Idle,
    /// Work is complete and needs nothing more.
    Done,
}

/// A failure as JSON output reports it: under the daemon's code when it has a
/// specific one, or the code of a refusal the CLI raised, otherwise
/// `command_failed`.
pub fn json_error(error: &anyhow::Error) -> CommandError {
    let code = error_code(error)
        .filter(|code| *code != ErrorCode::OperationFailed)
        .map_or_else(|| "command_failed".to_owned(), |code| code.to_string());
    CommandError {
        error: ErrorDetail {
            code,
            message: format!("{error:#}"),
        },
    }
}

fn error_code(error: &anyhow::Error) -> Option<ErrorCode> {
    if let Some(remote) = error.downcast_ref::<RemoteError>() {
        return Some(remote.code.clone());
    }
    if let Some(Failed(failure)) = error.downcast_ref::<Failed>() {
        return Some(failure.code());
    }
    if error.downcast_ref::<SetupVerificationFailure>().is_some() {
        return Some(ErrorCode::SetupFailed);
    }
    if let Some(Undecided(request)) = error.downcast_ref::<Undecided>()
        && request.status == DecisionStatus::Denied
    {
        return Some(ErrorCode::ApprovalDenied);
    }
    Reason::of(error).map(Reason::code)
}

/// Print the help or version text clap reports as a parse error, which clap's
/// own printing would not end with the status a closed stdout gets.
pub fn print_clap_output(error: &clap::Error) {
    out!("{}", Palette::stdout(false).styled(&error.render()));
}

#[derive(Clone, Copy)]
pub struct Palette {
    enabled: bool,
}

impl Palette {
    pub fn stdout(json: bool) -> Self {
        Self::detect(!json && io::stdout().is_terminal())
    }

    pub fn stderr(json: bool) -> Self {
        Self::detect(!json && io::stderr().is_terminal())
    }

    /// For rows a picker shows on the terminal, wherever they are written.
    pub fn picker() -> Self {
        Self::detect(true)
    }

    fn detect(text_terminal: bool) -> Self {
        Self::for_environment(text_terminal, terminal().no_color.as_deref(), term())
    }

    fn for_environment(
        text_terminal: bool,
        no_color: Option<&OsStr>,
        term: Option<&OsStr>,
    ) -> Self {
        Self {
            enabled: text_terminal
                && !no_color.is_some_and(|value| !value.is_empty())
                && term != Some(OsStr::new("dumb")),
        }
    }

    /// Clap's styled text, such as help, with its styles only when enabled.
    pub fn styled(self, text: &clap::builder::StyledStr) -> String {
        if self.enabled {
            text.ansi().to_string()
        } else {
            text.to_string()
        }
    }

    pub fn paint(self, style: Style, value: impl Display) -> String {
        if !self.enabled {
            return value.to_string();
        }
        let code = match style {
            Style::Heading => "1;36",
            Style::Success => "32",
            Style::Warning => "33",
            Style::Error => "1;31",
            Style::Muted => "2",
            Style::Attention => "1;33",
            Style::Active => "36",
            Style::Idle => "34",
            Style::Done => "2;32",
        };
        format!("\x1b[{code}m{value}\x1b[0m")
    }

    pub fn workspace_state(self, state: WorkspaceState) -> String {
        self.paint(workspace_state_style(state), state)
    }

    pub fn simulator_state(self, state: SimulatorState) -> String {
        self.paint(
            match state {
                SimulatorState::Leased => Style::Success,
                SimulatorState::Idle => Style::Muted,
                SimulatorState::Creating | SimulatorState::Booting => Style::Warning,
                SimulatorState::Failed => Style::Error,
            },
            state,
        )
    }

    pub fn review_state(self, state: ReviewState) -> String {
        self.paint(
            match state {
                ReviewState::Approved => Style::Success,
                ReviewState::ChangesRequested => Style::Error,
                ReviewState::Commented | ReviewState::Unreviewed => Style::Muted,
            },
            state,
        )
    }

    pub fn check_result(self, result: CheckState) -> String {
        self.paint(
            match result {
                CheckState::Success => Style::Success,
                result if result.failed() || result == CheckState::ActionRequired => Style::Error,
                result if !result.complete() => Style::Warning,
                _ => Style::Muted,
            },
            result,
        )
    }

    pub fn execution_state(self, state: ExecutionState) -> String {
        self.paint(
            match state {
                ExecutionState::Unknown => Style::Warning,
                _ => Style::Success,
            },
            state,
        )
    }
}

impl item_text::Paint for Palette {
    fn paint(&self, mark: Mark, text: &str) -> String {
        match mark {
            Mark::Heading => Palette::paint(*self, Style::Heading, text),
            Mark::Warning => Palette::paint(*self, Style::Warning, text),
            Mark::Error => Palette::paint(*self, Style::Error, text),
            Mark::Review(state) => self.review_state(state),
            Mark::Check(result) => self.check_result(result),
        }
    }
}

pub fn workspace_state_style(state: WorkspaceState) -> Style {
    match state {
        WorkspaceState::Ready => Style::Success,
        WorkspaceState::Failed => Style::Error,
        WorkspaceState::Preparing
        | WorkspaceState::Stopping
        | WorkspaceState::Removing
        | WorkspaceState::Reconciling
        | WorkspaceState::Restoring
        | WorkspaceState::Updating => Style::Warning,
    }
}

#[cfg(test)]
mod tests;
