use std::{ffi::OsString, io::Write, path::Path};

use clap_complete::env::EnvCompleter;

/// clap's script, except that it rejoins the words readline split at
/// `COMP_WORDBREAKS`, by whether whitespace separates them on the line.
/// Readline splits `push=p` into `push`, `=` and `p`, and replaces only the
/// `p`; the script passes `push=p` as one word and drops `push=` from each
/// reply. bash 3 keeps the word whole and still replaces only the `p`. A word that opens with a quote, as a condition does, passes without
/// it, since readline keeps the quote. The script passes clap's words
/// unchanged when the line does not spell them out, such as after a quote.
///
/// Readline closes the quote after the only reply, so a condition still open
/// gets a second one, which differs by a space that conditions ignore.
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
    local rest=${COMP_LINE:0:COMP_POINT} joined=() parts=0 broken= i word spaced
    for ((i = 0; i <= COMP_CWORD; i++)); do
        spaced=${rest%%[![:space:]]*}
        rest=${rest#"$spaced"}
        word=${COMP_WORDS[i]}
        if ((i == COMP_CWORD)); then
            word=$rest
        elif [[ $rest != "$word"* ]]; then
            joined=()
            break
        fi
        rest=${rest#"$word"}
        if [[ -n $spaced || $i -eq 0 ]]; then
            joined+=("$word")
            parts=1
        else
            joined[${#joined[@]}-1]+=$word
            ((parts++))
        fi
    done
    local last=$((${#joined[@]} - 1))
    if ((last >= 0 && parts > 1)) && [[ ${joined[last]} != *"$2" ]]; then
        last=-1
    fi
    if ((last >= 0)); then
        if ((parts > 1)); then
            broken=${joined[last]%"$2"}
        elif [[ "${BASH_VERSINFO[0]}" -ge 4 || ${COMP_WORDS[COMP_CWORD]} == [\'\"]* ]]; then
            joined[last]="$2"
        elif [[ ${joined[last]} == *"$2" ]]; then
            broken=${joined[last]%"$2"}
        fi
        _CLAP_COMPLETE_INDEX=$last
        words=("${joined[@]}" "${COMP_WORDS[@]:COMP_CWORD+1}")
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
    if ((${#COMPREPLY[@]} == 1)) && [[ $COMPREPLY == *\[* && ${COMPREPLY##*\[} != *\]* ]]; then
        COMPREPLY=("${COMPREPLY% }" "${COMPREPLY% } ")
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
