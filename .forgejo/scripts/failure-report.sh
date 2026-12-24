#!/usr/bin/env sh
# Prints the body of a check's failure issue from the check step's log, where
# a `==> ` line starts each check. The excerpt is the end of the failed
# check's output, or of the whole log when no check started.
#
# CHECK names what failed, such as `The nightly crates check`, RERUN the
# command that checks the fix, and SOURCE the URL of the workflow's file.
set -eu

[ $# -eq 1 ] || {
  echo "usage: $0 <log>" >&2
  exit 2
}
: "${CHECK:?}" "${RERUN:?}"
log=$1
EXCERPT_LINES=150

check=''
if [ -s "$log" ]; then
  start=$(grep -n '^==> ' "$log" | tail -n 1 | cut -d: -f1)
  [ -z "$start" ] || check=$(sed -n "${start}s/^==> //p" "$log")
  excerpt=$(tail -n "+${start:-1}" "$log" | tail -n "$EXCERPT_LINES")
else
  excerpt='The check step left no log.'
fi

commit=$(git rev-parse --short HEAD 2>/dev/null || echo 'an unknown commit')
if [ -n "$check" ]; then
  printf '%s failed on `main` at `%s` in `%s`.\n\n' "$CHECK" "$commit" "$check"
else
  printf '%s failed on `main` at `%s` before a check started.\n\n' "$CHECK" "$commit"
fi
printf 'The end of its output:\n\n~~~text\n%s\n~~~\n\n' "$excerpt"
printf 'After the fix merges, run `%s` to check it.\n\n' "$RERUN"
footer="$(date -u '+%Y-%m-%d %H:%M UTC')"
[ -z "${SOURCE:-}" ] || footer="[\`.forgejo/workflows/${SOURCE##*/}\`]($SOURCE) · $footer"
[ -z "${RUN_URL:-}" ] || footer="[run log]($RUN_URL) · $footer"
printf -- '---\n%s\n' "$footer"
