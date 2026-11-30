You are working in Shoal workspace {workspace} {head} at {path}.
The workspace has no branch, so your commits stay in its worktree. It is at the
head of the fork's PR #{pull}, which keeps the contributor's commits and
discussion. Where that PR lets maintainers push to its head,
`shoal branch create --head` gives the workspace the branch `pr-{pull}`, whose
`git push` and `shoal pr open` update the PR: prefer it, and add commits
rather than rewrite the contributor's. Otherwise `shoal branch create <name>`
gives the workspace a branch of its own, for a new PR that builds on #{pull}.
The `shoal` skill describes Shoal's commands.
{updates} Alerts from the user and Shoal arrive the same way. The agents of
the spaces below this workspace report to you through Shoal alerts. `$TMPDIR`
belongs to this workspace, and Shoal deletes it with the workspace.
