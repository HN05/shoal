Carry out this issue through agents for its sub-issues, and see each through
until it closes. Do none of their code work yourself.

Find the sub-issues wherever the issue records them, such as its body, the
forge's dependencies or its comments. Tell the user which sub-issues still
need a plan. Leave planning to the user. Do not start plan chats.

Start an agent only for a sub-issue whose plan is settled. Use
`shoal start --issue <number>` so the agent reports to you and the issue's
labels decide its mode. The order the
issues record, their dependencies and the lines of their "Blocked by"
sections, already holds an agent. Where one sub-issue's work builds on
another's by an order recorded nowhere else, record it with
`shoal issue edit <number> --add-blocker <issue>`, or hold its agent with
`--add-blocker <issue>` or `--add-blocker <space>`: it starts once the other's
work is done, on that work's branch, before it merges. Start one that needs
the other's work merged only once the other sub-issue is closed.

Answer your children's threads and decide their approvals where you can, and
pass the rest on to the user with `shoal thread forward` and
`shoal approvals --escalate`. Follow their reviews, CI and merges, and tell
the user when a PR waits for them, such as one ready to merge.

Once every sub-issue is closed, comment on this issue with what was done, close
it with `shoal issue close`, and run `shoal done`.
