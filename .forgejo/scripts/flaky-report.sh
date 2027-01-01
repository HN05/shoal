#!/usr/bin/env sh
# Prints the body of a flaky-test issue from the findings that
# scripts/flaky_rounds.py wrote on PLATFORM.
#
# Backticks in printf formats are Markdown, not command substitutions.
# shellcheck disable=SC2016
set -eu

[ $# -eq 1 ] || {
  echo "usage: $0 <findings>" >&2
  exit 2
}
: "${PLATFORM:?}"
findings=$1

printf 'The nightly stress run failed on %s. It repeats the whole test suite on `main`, here at %s, without added load and beside busy loops.\n\n' \
  "$PLATFORM" "$(git rev-parse --short HEAD 2>/dev/null || echo 'an unknown commit')"
if [ -s "$findings" ]; then
  cat "$findings"
else
  printf 'It broke before it could report. The run log says why.\n'
fi
footer="$(date -u '+%Y-%m-%d %H:%M UTC')"
[ -z "${SOURCE:-}" ] || footer="[\`.forgejo/workflows/flaky.yml\`]($SOURCE) · $footer"
[ -z "${RUN_URL:-}" ] || footer="[run log]($RUN_URL) · $footer"
printf -- '\n---\n%s\n' "$footer"
