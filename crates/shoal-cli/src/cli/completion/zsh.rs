use std::{ffi::OsString, io::Write, path::Path};

use clap_complete::env::{EnvCompleter, Zsh as Clap};

/// How clap's script passes the line, whose words zsh keeps as typed.
const RAW: &str = r#""${words[@]}""#;

/// The line with its current word as the shell reads it, without the quote
/// a condition such as `'m[memory/free<10GiB]'` opens with, which zsh keeps
/// before what completes it.
const TYPED: &str = r#""${(@)words[1,CURRENT-1]}" "$typed" "${(@)words[CURRENT+1,-1]}""#;

const FIRST: &str = "    local _CLAP_IFS=";

const CURRENT: &str = r#"    local typed=${(Q)words[CURRENT]}
    [[ -n $QIPREFIX ]] && typed=$IPREFIX$PREFIX
"#;

const VALUES: &str = "        local -a other=()\n";

const OPEN_VALUES: &str = "        local -a open=()\n";

const KEEP: &str = "            else\n                other+=";

/// Sets apart the values that leave a condition open, so that zsh neither
/// adds a space after them nor closes their quote. A `\:` belongs to the
/// value, and the first other `:` starts its description.
const KEEP_OPEN: &str = r#"            elif [[ "${completion%%[^\\]:*}" == *\[* && "${${completion%%[^\\]:*}##*\[}" != *\]* ]]; then
                open+=("$completion")
"#;

const DESCRIBE: &str = "        [[ -n $other ]]";

const DESCRIBE_OPEN: &str = "        [[ -n $open ]] && _describe -V 'values' open -S ''\n";

pub(crate) struct Zsh;

impl EnvCompleter for Zsh {
    fn name(&self) -> &'static str {
        Clap.name()
    }

    fn is(&self, name: &str) -> bool {
        Clap.is(name)
    }

    fn write_registration(
        &self,
        var: &str,
        name: &str,
        bin: &str,
        completer: &str,
        buf: &mut dyn Write,
    ) -> std::io::Result<()> {
        let mut script = Vec::new();
        Clap.write_registration(var, name, bin, completer, &mut script)?;
        let script = String::from_utf8(script).map_err(std::io::Error::other)?;
        let script = [
            (FIRST, CURRENT),
            (VALUES, OPEN_VALUES),
            (KEEP, KEEP_OPEN),
            (DESCRIBE, DESCRIBE_OPEN),
        ]
        .into_iter()
        .fold(script, |script, (before, added)| {
            script.replacen(before, &format!("{added}{before}"), 1)
        });
        buf.write_all(script.replacen(RAW, TYPED, 1).as_bytes())
    }

    fn write_complete(
        &self,
        cmd: &mut clap::Command,
        args: Vec<OsString>,
        current_dir: Option<&Path>,
        buf: &mut dyn Write,
    ) -> std::io::Result<()> {
        Clap.write_complete(cmd, args, current_dir, buf)
    }
}
