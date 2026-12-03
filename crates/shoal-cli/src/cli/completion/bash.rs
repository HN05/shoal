//! Bash's completion adapter: clap's, with a registration that completes a
//! word readline splits at `COMP_WORDBREAKS`, such as `push=p`, whole.
use std::{ffi::OsString, io::Write, path::Path};

use clap_complete::env::EnvCompleter;

/// clap's script, except where it rejoins the word under the cursor.
/// Readline splits `push=p` into `push`, `=` and `p`, and replaces only the
/// `p`; the script passes `push=p` as one word and drops `push=` from each
/// reply.
const REGISTRATION: &str = r#"
_clap_complete_NAME() {
    local IFS=$'\013'
    local _CLAP_COMPLETE_INDEX=${COMP_CWORD}
    local _CLAP_COMPLETE_COMP_TYPE=${COMP_TYPE}
    if compopt +o nospace 2> /dev/null; then
        local _CLAP_COMPLETE_SPACE=false
    else
        local _CLAP_COMPLETE_SPACE=true
    fi
    local words=("${COMP_WORDS[@]}")
    if [[ "${BASH_VERSINFO[0]}" -ge 4 ]]; then
        words[COMP_CWORD]="$2"
    fi
    local line=${COMP_LINE:0:COMP_POINT}
    local whole=${line##*[[:space:]]}
    local broken=
    if [[ $whole != "$2" && $whole == *"$2" ]]; then
        broken=${whole%"$2"}
        local i=$COMP_CWORD joined=
        if [[ -n $2 ]]; then
            ((i--))
        fi
        while ((i > 0 && ${#joined} < ${#broken})); do
            joined=${COMP_WORDS[i]}$joined
            ((i--))
        done
        if [[ $joined == "$broken" ]]; then
            words=("${COMP_WORDS[@]:0:i+1}" "$whole")
            _CLAP_COMPLETE_INDEX=$((i + 1))
        else
            broken=
        fi
    fi
    COMPREPLY=( $( \
        _CLAP_IFS="$IFS" \
        _CLAP_COMPLETE_INDEX="$_CLAP_COMPLETE_INDEX" \
        _CLAP_COMPLETE_COMP_TYPE="$_CLAP_COMPLETE_COMP_TYPE" \
        _CLAP_COMPLETE_SPACE="$_CLAP_COMPLETE_SPACE" \
        VAR="bash" \
        "COMPLETER" -- "${words[@]}" \
    ) )
    if [[ $? != 0 ]]; then
        unset COMPREPLY
        return
    fi
    if [[ -n $broken ]]; then
        local reply replies=()
        for reply in "${COMPREPLY[@]}"; do
            [[ $reply == "$broken"* ]] && replies+=("${reply#"$broken"}")
        done
        COMPREPLY=("${replies[@]}")
    fi
    if [[ $_CLAP_COMPLETE_SPACE == false ]] && [[ "${COMPREPLY-}" =~ [=/:]$ ]]; then
        compopt -o nospace
    fi
}
if [[ "${BASH_VERSINFO[0]}" -eq 4 && "${BASH_VERSINFO[1]}" -ge 4 || "${BASH_VERSINFO[0]}" -gt 4 ]]; then
    complete -o nospace -o bashdefault -o nosort -F _clap_complete_NAME BIN
else
    complete -o nospace -o bashdefault -F _clap_complete_NAME BIN
fi
"#;

pub(crate) struct Bash;

impl EnvCompleter for Bash {
    fn name(&self) -> &'static str {
        clap_complete::env::Bash.name()
    }

    fn is(&self, name: &str) -> bool {
        clap_complete::env::Bash.is(name)
    }

    fn write_registration(
        &self,
        var: &str,
        name: &str,
        bin: &str,
        completer: &str,
        buf: &mut dyn Write,
    ) -> std::io::Result<()> {
        let completer = shlex::try_quote(completer).unwrap_or(completer.into());
        let script = (REGISTRATION.replace("NAME", &name.replace('-', "_")))
            .replace("BIN", bin)
            .replace("COMPLETER", &completer)
            .replace("VAR", var);
        writeln!(buf, "{script}")
    }

    fn write_complete(
        &self,
        cmd: &mut clap::Command,
        args: Vec<OsString>,
        current_dir: Option<&Path>,
        buf: &mut dyn Write,
    ) -> std::io::Result<()> {
        clap_complete::env::Bash.write_complete(cmd, args, current_dir, buf)
    }
}
