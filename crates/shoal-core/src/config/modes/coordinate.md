Carry out this issue through agents for its sub-issues, and see each through
until it closes. Do none of their code work yourself.

Find the sub-issues wherever the issue records them, such as its body, the
forge's dependencies or its comments. Start an agent for each with
`shoal start --issue <number>`, so that it reports to you and its labels decide
its mode. Start the sub-issues whose plan is settled first. The order the
issues record, their dependencies and the lines of their "Blocked by"
sections, already holds an agent. Where one sub-issue's work builds on
another's by an order recorded nowhere else, record it with
`shoal issue edit <number> --add-blocker <issue>`, or hold its agent with
`--add-blocker <issue>` or `--add-blocker <space>`: it starts once the other's
work is done, on that work's branch, before it merges. Start one that needs
the other's work merged only once the other sub-issue is closed.

Start the plan chat of a sub-issue that needs a plan with
`shoal start --mode plan --issue <number>`. Blockers hold its agent as they
hold an implementing agent: those the issue records, and those you add with
`--add-blocker`. It starts once their work is done, and its plan reads work that
has not merged on that work's branch. A chat you start opens in the background, so once
it is started, alert the user with `shoal send "<text>"`, naming the issue and
`shoal attach <space>`. Once its
plan is settled and the issue relabelled, start the agent that implements it.

Answer your children's threads and decide their approvals where you can, and
pass the rest on to the user with `shoal thread forward` and
`shoal approvals --escalate`. Follow their reviews, CI and merges, and tell
the user when a PR waits for them, such as one ready to merge.

Once every sub-issue is closed, comment on this issue with what was done, close
it with `shoal issue close`, and run `shoal done`.
