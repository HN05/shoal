#!/usr/bin/env sh
# Prints the body of the flaky test report from the sections that
# scripts/flaky_rounds.py wrote, LINUX and MACOS. A platform without a section
# is named as missing.
#
# Backticks in printf formats are Markdown, not command substitutions.
# shellcheck disable=SC2016
set -eu

section() {
  if [ -n "$2" ]; then
    printf '%s\n\n' "$2"
  else
    printf '### %s\n\n> [!WARNING]\n> No rounds have finished on %s in this run. Its job still waits for a runner, still runs, or broke before it could report. The run log says which.\n\n' "$1" "$1"
  fi
}

printf '<!-- shoal:flaky-test-report -->\n'
printf 'Nightly stress run: the whole test suite, repeated on `main` at %s, without added load and beside busy loops.\n\n' \
  "$(git rev-parse --short HEAD 2>/dev/null || echo 'an unknown commit')"
printf 'A test listed here failed on unchanged code, so it is flaky. Open an issue with its log excerpt and fix the cause (AGENTS.md, CI).\n\n'
section Linux "${LINUX:-}"
section macOS "${MACOS:-}"
footer="updated $(date -u '+%Y-%m-%d %H:%M UTC')"
[ -z "${SOURCE:-}" ] || footer="[\`.forgejo/workflows/flaky.yml\`]($SOURCE) · $footer"
[ -z "${RUN_URL:-}" ] || footer="[run log]($RUN_URL) · $footer"
printf -- '---\n%s\n' "$footer"
