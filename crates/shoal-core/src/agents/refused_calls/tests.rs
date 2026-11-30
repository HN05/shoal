use super::*;

#[test]
fn a_shoal_command_in_a_pipe_a_list_or_a_loop_combines_shoal() {
    for command in [
        "shoal list | python3 -c 'import json, sys; print(json.load(sys.stdin))'",
        "for n in 4042 4043; do shoal start --issue $n --agent claude 2>/dev/null | python3 -c 'x'; done",
        "for n in 4042 4043; do shoal start --issue $n; done",
        "cargo fmt --all && shoal pr open --label type/bug",
        "git push; shoal ready",
        "while shoal watch pr --timeout 60; do :; done",
        "shoal pr comment --body \"$(cat notes.md)\"",
        "printf '%s' \"$(shoal list)\"",
        "echo \"`shoal list`\" | jq .",
        "cat <<EOF\n$(shoal list)\nEOF",
        "ls target | xargs shoal files add",
        "SHOAL_OUTPUT=json /usr/local/bin/shoal list && echo listed",
        "shoal ready &\nwait",
        "2>/dev/null shoal list | jq .",
        "2> /dev/null >out.json shoal list && cat out.json",
        "<<<\"$body\" shoal issue open --title T --body-file - | jq .",
        "<<< \"$body\" shoal issue open --title T --body-file - | jq .",
        "0<<'EOF' shoal issue open --title T --body-file - | jq .\nbody\nEOF",
        // A word that names Shoal counts wherever it stands.
        "rg shoal crates | head",
    ] {
        assert!(combines_shoal(command), "{command}");
    }
}

#[test]
fn a_lone_shoal_command_or_one_without_shoal_does_not() {
    for command in [
        "shoal start --issue 4042 --agent claude",
        "shoal send 3.1 'a | b && c; for x'",
        "shoal list --json 2>&1 >listed.json",
        "SHOAL_OUTPUT=json shoal list # | grep",
        "2> /dev/null shoal list",
        "shoal issue open --title T --body-file - <<< \"a | b\"",
        "shoal issue open --title T --body-file - <<'EOF'\nRead it | then act; done\nEOF",
        "cargo build | tail -5 && git push",
        "for n in 1 2; do echo $n; done",
    ] {
        assert!(!combines_shoal(command), "{command}");
    }
}
