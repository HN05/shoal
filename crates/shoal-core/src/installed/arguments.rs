use std::ffi::OsString;

pub fn arguments() -> Vec<OsString> {
    std::env::args_os().skip(1).collect()
}

pub fn arguments_with(option: &str, value: Option<impl ToString>) -> Vec<OsString> {
    match value {
        Some(value) => replace_option(arguments(), option, &value.to_string()),
        None => arguments(),
    }
}

pub fn replace_option(
    arguments: impl IntoIterator<Item = OsString>,
    option: &str,
    value: &str,
) -> Vec<OsString> {
    let mut replaced = without_option(arguments, option);
    replaced.extend([option.into(), value.into()]);
    replaced
}

pub fn without_option(
    arguments: impl IntoIterator<Item = OsString>,
    option: &str,
) -> Vec<OsString> {
    // A short option's value may follow it directly, as in `-sapi`.
    let inline = if option.starts_with("--") {
        format!("{option}=")
    } else {
        option.to_owned()
    };
    let mut kept = Vec::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if argument == option {
            arguments.next();
        } else if !argument
            .to_str()
            .is_some_and(|argument| argument.starts_with(&inline))
        {
            kept.push(argument);
        }
    }
    kept
}

pub fn with_flag(mut arguments: Vec<OsString>, flag: &str) -> Vec<OsString> {
    if !arguments.iter().any(|argument| argument == flag) {
        arguments.push(flag.into());
    }
    arguments
}

#[cfg(test)]
mod tests;
