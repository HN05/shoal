use std::{ffi::OsStr, path::Path, process::Command};

pub(super) fn runs_cargo(command: &Command) -> bool {
    let mut args = command.get_args();
    match wrapped_program(command.get_program(), &mut args) {
        Some("cargo") => true,
        Some("sh" | "bash" | "dash" | "zsh" | "ksh") => {
            shell_script(args).is_some_and(shell_runs_cargo)
        }
        _ => false,
    }
}

fn wrapped_program<'a>(
    mut program: &'a OsStr,
    args: &mut impl Iterator<Item = &'a OsStr>,
) -> Option<&'a str> {
    loop {
        let name = Path::new(program).file_name()?.to_str()?;
        if name != "env" {
            return Some(name);
        }
        program = env_program(args)?;
    }
}

fn env_program<'a>(args: &mut impl Iterator<Item = &'a OsStr>) -> Option<&'a OsStr> {
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "--" => break,
            "-u" | "--unset" | "-C" | "--chdir" | "-a" | "--argv0" => {
                args.next()?;
            }
            option if option.starts_with('-') => continue,
            assignment if assignment.contains('=') => break,
            _ => return Some(arg),
        }
    }
    args.find(|arg| !arg.as_encoded_bytes().contains(&b'='))
}

fn shell_script<'a>(mut args: impl Iterator<Item = &'a OsStr>) -> Option<&'a str> {
    let mut command = false;
    while let Some(arg) = args.next() {
        match arg.to_str()? {
            "--" if command => return args.next()?.to_str(),
            "--" | "-" => return None,
            "-o" | "+o" | "-O" | "+O" | "--rcfile" | "--init-file" => {
                args.next()?;
            }
            flag if flag.starts_with("--") || flag.starts_with('+') => continue,
            flag if flag.starts_with('-') => command |= flag.contains('c'),
            script => return command.then_some(script),
        }
    }
    None
}

fn shell_runs_cargo(script: &str) -> bool {
    if script
        .trim()
        .contains([';', '|', '&', '\n', '`', '$', '(', ')'])
    {
        return false;
    }
    let mut words = script.split_ascii_whitespace().map(OsStr::new);
    let Some(program) =
        words.find(|word| *word != "exec" && !word.as_encoded_bytes().contains(&b'='))
    else {
        return false;
    };
    wrapped_program(program, &mut words) == Some("cargo")
}

#[cfg(test)]
mod tests;
