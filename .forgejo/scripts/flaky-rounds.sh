#!/usr/bin/env sh
# A flaky-test job's rounds, ROUNDS of each condition. Sets the step output
# `section` to the platform's section of the report, and ROUNDS_STATUS for the
# later step that fails the job, since what was found is published first.
set -eu

status=0
python3 scripts/flaky_rounds.py --rounds "$ROUNDS" --section section.md || status=$?
{
  echo 'section<<END_OF_SECTION'
  cat section.md
  echo END_OF_SECTION
} >>"$GITHUB_OUTPUT"
echo "ROUNDS_STATUS=$status" >>"$GITHUB_ENV"
