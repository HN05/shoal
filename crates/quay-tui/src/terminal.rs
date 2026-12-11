pub mod background;

use std::io::{self, Stdout};

use anyhow::Result;
use crossterm::{
    clipboard::CopyToClipboard,
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{Terminal, backend::CrosstermBackend};

/// The user's terminal while the client draws on it: its alternate screen,
/// in raw mode, with pastes and the mouse wheel reported. Dropping it gives
/// the terminal back as it was.
pub struct Screen {
    pub terminal: Terminal<CrosstermBackend<Stdout>>,
    /// The terminal's background colour, when it told it.
    pub background: Option<background::Rgb>,
}

impl Screen {
    pub fn enter() -> Result<Self> {
        enable_raw_mode()?;
        // From here on the terminal is the client's, so a failure below
        // must give it back too.
        let mut screen = Self {
            terminal: Terminal::new(CrosstermBackend::new(io::stdout()))?,
            background: None,
        };
        screen.background = background::query();
        take()?;
        Ok(screen)
    }

    /// Ask the terminal to put `text` on the user's clipboard. A terminal
    /// that copies for no program leaves the clipboard as it was.
    pub fn copy(&mut self, text: &str) -> Result<()> {
        execute!(io::stdout(), CopyToClipboard::to_clipboard_from(text))?;
        Ok(())
    }

    /// Give the terminal back while `run` uses it, then take it again. The
    /// alternate screen is then empty, so the next frame draws whole, onto
    /// a terminal that remembers no frame.
    pub fn lend<T>(&mut self, run: impl FnOnce() -> T) -> Result<T> {
        give_back();
        let ran = run();
        enable_raw_mode()?;
        take()?;
        self.terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        Ok(ran)
    }
}

fn take() -> io::Result<()> {
    execute!(
        io::stdout(),
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )
}

fn give_back() {
    let _ = execute!(
        io::stdout(),
        DisableMouseCapture,
        DisableBracketedPaste,
        LeaveAlternateScreen
    );
    let _ = disable_raw_mode();
}

impl Drop for Screen {
    fn drop(&mut self) {
        give_back();
    }
}
