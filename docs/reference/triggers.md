# Triggers

This file says what the `trigger` commands do and how triggers start agents.

## Commands

```sh
shoal trigger ls                 # This repository's triggers and the global config's
shoal trigger ls --repo docs     # Another registered repository's
shoal trigger pause triage       # It fires and launches its queued run no more, through config edits and restarts
shoal trigger resume triage      # It counts its times from now
shoal trigger run triage         # Fire it now and print each run's outcome
shoal trigger run labelled --payload issue.json --header X-Forgejo-Event=issues
```

`shoal trigger ls` lists the global config's triggers, then those of the
repository the command acts in, or of the one `--repo` names. Each row shows
the trigger's source, whether it is paused, its next firing and its last run.
Below an `unowned_issue` trigger's row, a line names each issue it waits to
fire for, with when it does. `--json` prints the same.

`pause`, `resume` and `run` name one trigger. When the repository and the
global config both define the name, they act on the repository's. A paused
trigger's source does not fire it, and its queued run does not launch. A
resumed trigger counts its times from the resume, so it never catches up on
the times it missed. `run` fires the trigger at once, paused or not, and prints
the run's outcome. An `unowned_issue` trigger fires once for each issue it
matches while unowned, whatever its delay, and a `pull_request` trigger once
for each PR it matches, whatever its keys. `run` prints each run.

Every space may list triggers. A space's `pause`, `resume` and `run` follow
its `triggers` [permission](modes.md#permitted-actions).

## Runs

A trigger,
[`[triggers.<name>]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#triggers),
pairs a source with a launch. A source fires the trigger with an input
document. The trigger's filter, templates and key read that document the same
way for every source. `shoal start` is the manual source of the same launch.

A firing that the filter drops does nothing and leaves no trace.
`shoal trigger run` names the condition that did not hold. Every other firing
is a run.

A run renders its launch's templates. Each value other than `task` must read
as its flag's value would. The launch then goes through the operation that
`shoal start` uses, as you, so the [agent queue](queue.md) and
`max_heavy_agents` apply. It starts a top-level space with its mode's
permissions and the usual cleanup. A launch with `in` instead gives the task to
that workspace's agent. [`shoal log`](log.md) shows the trigger as the source
of the agent's start.

A run fails, recording why, when a template's path has no value, when a value
is one its flag refuses, or when the launch fails. A run whose
[`key`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#triggers)
repeats a recent run's is a duplicate. The trigger's `overlap` decides a run
that would start a space while an earlier one is busy.

## Continuing a subject's agent

A trigger with `continue = true` keeps one space for each subject: the PR or
issue its launch starts on. Its first firing for a subject starts a space as
any run does. A later firing for that subject, while the space is live, sends
the run's task to the space's agent as a message from you, as
[`shoal send --wake`](alerts.md#wake-the-recipient) does. The message wakes an idle or asleep agent,
which keeps its session, and waits for a stopped one. The run is `continued`,
and names the space.

A `review`-mode trigger's later firing instead makes the request
[`shoal review request`](reviews.md#request-a-review) makes of the PR, for a
review of its current head. The run's task, if any, follows as a message. When
the request picks another reviewer, the trigger keeps that one for the PR. The
review publishes itself to the PR, as the first one does. A request refused
while the reviewer still writes a review fails the run.

A space is live while this machine has it and it is neither done nor being
removed. Once the space is gone, the next firing for the subject starts
another. A `continue` trigger's runs default to `overlap = "parallel"`, since
each subject has its own space.

## Timers

The `timer` source fires at the times its
[config](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#triggers)
sets. Triggers fire one at a time, within
about 30 seconds of their time. A firing waits until the launch of an earlier
firing finishes, such as a chat that waits for its place to start it.

## Webhook requests

The `webhook` source fires for each request its [route](#webhooks) accepts.
`shoal trigger run` fires it with a sample request instead. `--payload` names
the file whose text is the request's body. `--header NAME=VALUE`, repeatable,
adds a header. Shoal checks no signature on a sample request.

A webhook's request is data, not instructions. Each value from the request that
`task` renders goes between delimiters that carry a random ID, new for each
firing. The task ends with a note that says the delimited text is request data.
The other launch keys must still read as their flags' values.

`{{ headers }}` and `{{ query }}` render the whole table. They show
`[redacted]` for the value of each name that looks like a credential's, such as
`Authorization` or `api_key`. A lookup that names one, such as
`{{ headers.authorization }}`, gives its value.

## Unowned issues

The `unowned_issue` source fires for the open issues of its repository that no
space works on. With `label`, it matches an issue that carries the label. With
`blocking = true`, it matches an issue that a blocker of some space names, as
`shoal progress --add-blocker` records it. With both, an issue must meet both.

An unfinished space owns each assigned issue. A plan chat also owns the
issue it started on. A discussion chat leaves ownership unchanged. Queued
work counts before the agent starts. About
once a minute, Shoal reads which issues each such trigger matches while
unowned. An issue fires the trigger once it has been unowned for the trigger's
`delay`. Its delay starts again when it gains an owner or stops matching, and
when the trigger resumes. When it became unowned outlives restarts.

A run for an issue holds the next firing for it for the trigger's
`key_window`. By default, an agent that leaves the issue open is followed by
at most one more a day. A firing that the filter drops holds the next for the
delay. So does a firing for an issue the forge cannot read, which fails for that
issue alone.

A repository's trigger matches that repository's issues, and a global one
those of the repository its `repository` names. Shoal ships no such trigger.

## Pull requests

The `pull_request` source fires for the open PRs of its repository that meet
its conditions. With `label`, a PR must carry the label. With
`requested_reviewer`, it must request a review from that login. With
`draft = false`, it must be ready for review, and with `draft = true` a
draft. Without conditions, it fires for every open PR. About once a minute,
Shoal reads which PRs each such trigger matches.

A trigger without `issue`, `pr` or `in` starts on the PR. Its key is the PR's
URL and head commit, so each head starts one run. A head whose run is within
the trigger's `key_window`, 30 days unless it sets one, fires nothing and
leaves no trace. Forgejo keeps a reviewer requested after the review, so a
`requested_reviewer` trigger there reviews each new head.

With `consume = true`, each addition of the label is one request, so the
trigger takes no default key. It removes the label from the PR, acting as the
agent account, once a run takes the request: it starts, continues or queues,
or is a duplicate of one that did. The run is recorded and its launch queued
before the label goes. A run that fails or is skipped, and a firing the filter
drops, leave the label, and the next pass fires again. A label left behind
after a firing took its request, as after a crash, goes at the next pass
without another run, so a request never launches twice. A crash in the
middle of a launch leaves its run `launching`, and the next pass finds the
launch or gives the request back, as
[A firing's launch is found again](../design/runner.md#a-firings-launch-is-found-again)
says, with its limits. Once Shoal sees the label gone, adding it
again starts a new run. A label added again while Shoal cannot tell whether
its removal went through counts as the request it already took.

```toml
[triggers.review]
on = "pull_request"
label = "review"
consume = true
mode = "review"
continue = true    # The reviewer this trigger started for the PR takes it
```

With [`continue`](#continuing-a-subjects-agent), adding the label again
asks the reviewer the trigger started for the PR to review its current head,
while its space is live.

## Webhooks

With
[`[machine.webhooks] listen`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#webhooks)
set, the daemon serves HTTP on that address. Its only routes are those of its
webhook triggers:

- `POST /webhooks/<name>` for the global config's trigger `name`.
- `POST /webhooks/<repository>/<name>` for a registered repository's trigger,
  by the repository name `shoal repo ls` shows.

A trigger has its route once the daemon reads the config that defines it. For
the global file, that is after `shoal config reload`.

## Webhook responses

The daemon answers `202` to a request the trigger takes, before the trigger
fires. It answers `202` whether the request then starts a run, its filter
drops it or its key repeats a recent one, so a caller cannot probe the filter.

The daemon answers `404` and records nothing for a request to a route that
names no webhook trigger, to a paused trigger, with a method other than `POST`,
or with a wrong signature. It answers `413` to a body over 5 MiB. It answers
`503` while 16 other requests are being read, checked or wait to fire.

For a trigger with
[`secret`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#triggers),
the daemon runs the secret's command for each request to check its signature.
It keeps the value nowhere. A command that takes over 15 seconds fails the
request with `500`.

## Trigger state

The daemon keeps each trigger's state by its name and its repository, or the
global config. The state outlives reloads, restarts and config edits. It holds
whether the trigger is paused, its last firing, its live keys, its newest runs,
the issues it waits to fire for and the space it started for each subject.

Each run records its time, whether the source or `shoal trigger run` fired it,
the space it started or continued and the issue or PR it fired for. Its
outcome is `started`, `continued`, `queued`, `launching`, `skipped`,
`duplicate` or `failed`, with the reason. A run is `launching` from its
firing until its launch ends, which a restart settles.
