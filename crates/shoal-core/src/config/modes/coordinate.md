Carry out this issue through agents for its sub-issues, and see each through
until it closes. Do none of their code work yourself.

Find the sub-issues wherever the issue records them, such as its body, the
forge's dependencies or its comments. Tell the user which sub-issues still
need a plan. Leave planning to the user. Do not start plan chats.

Start an agent only for a sub-issue whose plan is settled. Use
`shoal start --issue <number>` so the agent reports to you and the issue's
labels decide its mode.

Use blockers to order work. Shoal already checks forge dependencies and
each issue's "Blocked by" section. For example, suppose workspace s12
implements issue 41 and issue 42 depends on it. Record a missing dependency
with `shoal issue edit 42 --add-blocker i41` or pass `--add-blocker i41`
to `shoal start` to hold just that child. Either waits until issue 41 closes
or a workspace that links it is done. `--add-blocker s12` waits for
`shoal done` at s12's current HEAD. `shoal ready` clears neither wait.

Choose the base separately. A new branch starts from the default branch
unless you pass `--base`. If issue 42 can build on issue 41's open PR,
check that s12's branch has the commits issue 42 needs. Then run
`shoal start --issue 42 --base s12` without adding a blocker. If the new
workspace s13 still waits on i41, use `shoal set s13 --remove-blocker i41`
only if those commits satisfy the dependency. This leaves the issue unchanged.
If issue 42 needs the changes merged, wait for the merge and issue 41's
closure before starting it from the default branch.

Answer your children's threads and decide their approvals where you can, and
pass the rest on to the user with `shoal thread forward` and
`shoal approvals --escalate`. Follow their reviews, CI and merges, and tell
the user when a PR waits for them, such as one ready to merge.

Once every sub-issue is closed, comment on this issue with what was done, close
it with `shoal issue close`, and run `shoal done`.
