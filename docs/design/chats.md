# Chats

A chat has an agent working in the registered checkout or in `root_dir`.
Several conversations can share a checkout. Starting one needs no new branch,
worktree setup or successful sync. The checkout may be offline or diverged.

## What chats get

Check the resource an operation requires. For example, opening a PR needs a
branch, while discussing an issue needs only the repository. Route messages,
threads, approvals and child launches through the same paths as workspaces.
This keeps [scope](permissions.md#scope) intact when a chat becomes a workspace.

Reading a workspace exposes its live files without moving the agent.
[Conversion](spaces.md#conversion) changes the agent's working directory.
A repository chat can become a workspace. A repositoryless chat can hold
additional worktrees and continue coordinating from its original directory.

## The chat's agent

Record the chat before opening a terminal so detach instructions can name
its number. Use the recorded place for attachment and the
[ownership label](terminals.md#labels-prove-ownership-of-zmx-sessions)
for removal. Names can repeat or change.

Use the same tracked execution, queue and turn hooks as a workspace.
A clean exit needs no alert because the user is in the conversation.
Keep the stopped session for [resume](../reference/chats.md#stop-and-resume).
A chat awaiting automatic restore still receives child events. Otherwise,
route events past a stopped chat and pass undecided approvals up the tree.

## Removal

Stopping preserves the conversation. Removal takes the subtree and saves
a [removal record](cleanup.md#removal-records) unless the chat is disposable.
There is no Git state to protect for the chat itself. Cleanup still checks
agent activity, saved work and other [retention rules](../reference/removal.md#chats).

## Master session

A mode with `repository = false` starts in `root_dir` with global settings.
This lets one tracked agent coordinate children across repositories.
The built-in `orchestrate` mode also grants
[`control_any_space`](permissions.md#reaching-any-space) directly.
That permission extends its reach beyond its subtree.

The session has no repository for links. Resolve forge permissions in the
target repository and keep proposals there. An unregistered repository
cannot store a proposal, so opening an issue there requires direct permission.
