//! The note an agent receives after its tool's permission check refuses a
//! shell call that runs a `shoal` command alongside other commands: the
//! check judged the combination, and the `shoal` command alone may pass.
//! See `docs/design/agents.md`.
mod commands;

/// What an agent's hook event says about refused calls, in the terms its
/// integration reads from the event.
#[derive(Debug, PartialEq, Eq)]
pub enum RefusalEvent {
    /// The permission check refused the shell call `call`, which would have
    /// run `command`.
    Refused { call: String, command: String },
    /// Every call of a batch has resolved, before the agent's next request.
    Batch { calls: Vec<String> },
}

/// What the agent is told after the check refused a call
/// [`combines_shoal`] holds for.
pub const NOTE: &str = "The permission check refused that Bash call as a whole, \
    not the `shoal` command in it: on its own, that command may well pass. Before \
    you report the refusal or ask the user, run each `shoal` command the call held \
    as a Bash call of its own, with any loop variables and substitutions filled in.";

/// The directory below the agent's temporary directory where its hooks keep
/// the refused calls that await their note.
pub const RECORDS: &str = "shoal-refused-calls";

/// Whether the shell `command` runs a `shoal` command along with other
/// commands, in a pipe, a list, a loop or a substitution. It errs towards
/// yes: a needless note costs the agent little, a missing one its action.
pub fn combines_shoal(command: &str) -> bool {
    let parsed = commands::parse(command);
    let mut compound = parsed.substitutes;
    let mut programs = Vec::new();
    for words in &parsed.commands {
        let program = program(words);
        compound |= program.loops;
        programs.extend(program.words);
    }
    programs.iter().any(|words| runs_shoal(words)) && (compound || programs.len() > 1)
}

/// What a simple command runs.
struct Program<'a> {
    /// Its words from the program on, without the keywords and assignments
    /// before it; `None` for keywords alone, such as `done`, or the head of
    /// a `for` loop.
    words: Option<&'a [String]>,
    /// Whether it opens a loop or a `case`, whose body runs repeatedly or
    /// not at all.
    loops: bool,
}

/// Shell keywords before a command that run it once.
const PREFIXES: [&str; 12] = [
    "!", "{", "}", "do", "done", "then", "else", "elif", "fi", "esac", "time", "if",
];

/// Shell keywords before a command that run it each round of a loop.
const CONDITIONS: [&str; 2] = ["while", "until"];

/// Shell keywords that open a loop or a `case` with words that run nothing.
const HEADS: [&str; 3] = ["for", "select", "case"];

fn program(words: &[String]) -> Program<'_> {
    let mut loops = false;
    let mut operand = false;
    for (index, word) in words.iter().enumerate() {
        if std::mem::take(&mut operand) {
            continue;
        }
        if let Some(target) = redirection(word) {
            operand = target.is_empty();
        } else if CONDITIONS.contains(&word.as_str()) {
            loops = true;
        } else if HEADS.contains(&word.as_str()) {
            return Program {
                words: None,
                loops: true,
            };
        } else if !PREFIXES.contains(&word.as_str()) && !assigns(word) {
            return Program {
                words: Some(&words[index..]),
                loops,
            };
        }
    }
    Program { words: None, loops }
}

/// Redirection operators, longest first.
const REDIRECTIONS: [&str; 10] = ["<<<", "&>>", "&>", ">>", ">&", "<&", "<>", ">|", ">", "<"];

/// The target of `word` when it redirects, such as `2>/dev/null`, which is
/// empty when the next word names it.
fn redirection(word: &str) -> Option<&str> {
    let operator = word.trim_start_matches(|c: char| c.is_ascii_digit());
    REDIRECTIONS
        .iter()
        .find_map(|redirection| operator.strip_prefix(redirection))
}

/// Programs that run the command their later words name.
const WRAPPERS: [&str; 8] = [
    "env", "command", "exec", "nohup", "xargs", "sudo", "timeout", "nice",
];

/// Whether `words`, a simple command from its program on, run Shoal, by
/// name or through a wrapper such as `xargs`.
fn runs_shoal(words: &[String]) -> bool {
    let is_shoal = |word: &String| word == "shoal" || word.ends_with("/shoal");
    match words.split_first() {
        Some((program, _)) if is_shoal(program) => true,
        Some((program, rest)) if WRAPPERS.contains(&program.as_str()) => rest.iter().any(is_shoal),
        _ => false,
    }
}

/// Whether `word` assigns a variable, as `NAME=value` before a command does.
fn assigns(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests;
