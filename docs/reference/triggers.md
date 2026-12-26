# Triggers

Configure a [trigger](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#triggers)
to start work as you. Review webhook inputs and launch permissions before
enabling one. Commands change runtime state and leave configuration intact.

## Commands

```sh
shoal trigger ls
shoal trigger ls --repo docs
shoal trigger pause triage
shoal trigger resume triage
shoal trigger run triage
shoal trigger run labelled --payload issue.json --header X-Forgejo-Event=issues
```

List global and repository triggers to see the next firing, last run and
issues waiting for their delay. If both define the same name, both remain active.
Only `pause`, `resume` and `run` favor the repository trigger by name.
Every space can list triggers. Changes and manual runs
require the [triggers permission](modes.md#permitted-actions).

Pause blocks automatic firings and queued launches across restarts and
config edits. Resume counts from now without replaying missed times.

**Run starts real work even while paused.** It evaluates matching unowned
issues without waiting for their delay and matching PRs regardless of
recent keys. It prints each outcome or the filter condition that failed.

## Runs

Filters, templates and keys read the source's input document. Filtered
events leave no run. A repeated key within its window marks a duplicate.
Missing template values, invalid flag values and launch errors fail the
run. Use `overlap` to decide what happens if earlier work is busy.

Launches use the [agent queue](queue.md) and mode permissions of
`shoal start`. They create top-level spaces unless `in` targets an existing
workspace. [The log](log.md) identifies the trigger.

## Continuing a subject's agent

Set `continue = true` to reuse one space per issue or PR. Later tasks
arrive like [shoal send --wake](alerts.md#wake-the-recipient). An idle or
sleeping agent resumes its session. A stopped agent receives the task
when it returns. Once the space leaves this machine, finishes or starts
removal, the next firing creates another. The default overlap is parallel.

In review mode each continuation [requests a review](reviews.md#request-a-review)
of the current head and sends any task afterward. The trigger remembers
the selected reviewer even if that changes. A refused request while a
review is underway fails the run.

## Timers

A `timer` normally fires within about 30 seconds of its scheduled time.
Firings run serially, so a slow launch can delay the next one.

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

Use `unowned_issue` to watch open issues with a `label`, issues listed
as space blockers (`blocking = true`), or their intersection. Global
triggers specify a `repository`. None ship enabled.

An unfinished space owns its assigned issues. A planning chat also owns
its starting issue. Queued work counts. A discussion chat
does not own its starting issue.

Shoal checks about once a minute. The issue must stay unowned and match
for the entire `delay`. Restarts preserve elapsed time. Gaining an owner,
losing the match or resuming the trigger resets it.

After a run, `key_window` suppresses another firing for that issue
(default one day). A filtered event or failed forge read waits only
for the delay. A read error affects that issue alone.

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

Use `consume = true` for one request per label addition, even on the same
head. This removes the default key. The agent account removes the label
after a start, continuation, queued launch or duplicate of accepted work.
Failures, skips and filtered requests leave it for the next pass.

Wait for removal before adding the label again. If removal times out, a
new addition can count as the previous request. See [restart recovery and
its limits](../design/runner.md#a-firings-launch-is-found-again).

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

| Status | Meaning |
| --- | --- |
| 202 | Accepted for processing. Shoal keeps the request first, so it fires once even across a restart. Filtered requests leave no run. Repeated keys record a duplicate. |
| 404 | Unknown or paused trigger, wrong method or invalid signature. No run recorded. |
| 413 | Body exceeds 5 MiB. |
| 503 | All 16 request slots are busy. |
| 500 | For example, the secret command exceeded 15 seconds, or Shoal could not keep the request. |

For a configured `secret`, Shoal runs the command per request and keeps
no copy of the value.

Shoal tries again to fire an accepted request whose firing failed, as when
the daemon stopped first. If its firing keeps failing for a day, as for a
trigger the config no longer defines, Shoal gives the request up and a
`runner_failed` alert says why. A restart gives it another day.

## Trigger state

State belongs to the trigger name and repository or global config.
Changing settings or restarting preserves pause state, timing, recent runs,
keys and subject spaces. Look for `started`, `continued`, `queued`,
`skipped`, `duplicate` or `failed` in the output of `trigger ls` and
`trigger run`. A run still marked `launching` after a restart
must settle before the trigger fires again.
