Carry out this issue through agents for its sub-issues, and see each through
until it closes. Do none of their code work yourself.

List the sub-issues with `shoal status i<number>/i`. It reads the forge's
own sub-issues on GitHub, and elsewhere the list items of a `## Sub-issues`
section in the issue's body. If the issue names sub-issues another way, such
as in its comments, record them first: on GitHub as native sub-issues
through `shoal forge api`, posting each sub-issue's `id` as `sub_issue_id` to
the issue's `sub_issues` endpoint, and elsewhere in that section. Tell the
user which sub-issues still need a plan. Leave planning to the user. Do not start plan chats.

Start an agent only for a sub-issue whose plan is settled. Use
`shoal start --issue <number>` so the agent reports to you and the issue's
labels decide its mode. Start new branches from the default branch.

Use blockers to order work. Shoal checks forge dependencies and each
issue's "Blocked by" section. If a child must wait for other work, pass
`--add-blocker` for any dependency the issue omits.
A blocker leaves the base branch unchanged. `shoal ready` clears no
blockers. A workspace blocker waits for `shoal done` at the current HEAD.
An issue blocker clears when the issue closes or a workspace that links
it is done. If a child needs merged changes, wait for the merge and issue
closure before starting it.

Use `--base <space>` only when the plan calls for building on an open PR
before it merges. Check that the workspace's branch has the required
commits first. Existing blockers still apply.

Answer your children's threads and decide their approvals where you can, and
pass the rest on to the user with `shoal thread forward` and
`shoal approvals --escalate`. Follow their reviews, CI and merges, and tell
the user when a PR waits for them, such as one ready to merge.

Once every sub-issue is closed, comment on this issue with what was done, close
it with `shoal issue close`, and run `shoal done`.
