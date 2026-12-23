# Apps

This file says how apps built on Shoal use it.

## The library

An app other than the CLI, such as Quay, uses Shoal's protocol through the
`shoal-client` library and the `shoal-protocol` types it carries. It takes both
from the git tag of a Shoal release, with no features:

```toml
shoal-client = { git = "https://git.henriknordvik.com/HN05/shoal", tag = "<release tag>" }
shoal-protocol = { git = "https://git.henriknordvik.com/HN05/shoal", tag = "<release tag>" }
```

The library speaks only its own release's protocol. A daemon of another
release refuses it with `protocol_mismatch`, naming both versions, so the app
updates with Shoal.

`shoal_client` holds every request the CLI makes. Each is a function of the
module for its subject, such as `threads::post` or `leases::acquire_port`, and
returns its reply's types. The library also holds the logic the CLI applies on
its side, such as what `shoal view` reads in `views`. Its `output` module holds
the types that commands only print with [`--json`](output.md).

`shoal_protocol` holds the requests and replies at the same module paths, with
the types they carry. It also holds the logic over them that needs no
connection, such as where a space's agent sessions keep their files on this
machine.

## JSON-RPC

A program in any language, such as an editor plugin, calls Shoal through
`shoal rpc`. The process serves Shoal's public API over JSON-RPC 2.0 on its
standard input and output until its input ends. One process serves many
requests at once while subscriptions send updates. It acts as the caller
that starts it: an agent's process with its scope, the user's terminal as
the user. A process below an agent that cleared its scope token is refused. Diagnostics go to standard error, never to the protocol stream.

`shoal rpc --schema` prints the API's [OpenRPC](https://spec.open-rpc.org/)
1.4 description and exits. It needs no daemon. Bindings are generated from it.
Without Shoal installed, download the same file as `openrpc.json` from a
[release](https://github.com/HN05/shoal/releases), such as the latest one's
`https://github.com/HN05/shoal/releases/latest/download/openrpc.json`.

### Messages

Each message is a `Content-Length` header giving the body's length in UTF-8
bytes, a blank line (`\r\n\r\n`), then the JSON body, as in the LSP base
protocol. Other headers are read and ignored. A malformed header ends the
session with a parse error. Batches are not supported.

A request names its method and gives its parameters by name, as an object.
Its ID is an integer or a string, unique among the requests still pending:

```json
{"jsonrpc": "2.0", "id": 4, "method": "shoal/threads/post",
 "params": {"thread": "s12/t3", "text": "Looks good!"}}
```

### Initialize

Send `shoal/initialize` once, before any other request, with the protocol
the bindings speak and their name:

```json
{"jsonrpc": "2.0", "id": 1, "method": "shoal/initialize",
 "params": {"protocol": "0.11", "client": "shoal.lua"}}
```

The result gives the server's `protocol` and the Shoal release as `version`.
The protocol must match exactly. Another value fails with
`protocol_mismatch`, whose details name both, and the connection stays
uninitialized. Initialize again only on a new connection.

The protocol is `major.minor`, a string. Its minor number rises with every
change to a method, parameter, result, error or notification, and stays
through releases that change none.

### Methods

Each method is `shoal/<subject>/<operation>`:

| Method | Does |
| --- | --- |
| `shoal/spaces/list` | List the spaces on this machine the caller reads, or with `question: "control"` controls |
| `shoal/spaces/status` | Inspect a space: links, agents, leases and assignment |
| `shoal/spaces/resolve` | Resolve one [selector](../design/cli.md#selectors), such as `s12/t3` |
| `shoal/spaces/resolve_set` | Resolve a page of what selectors name together, such as `s:-done` |
| `shoal/spaces/resolve_current` | Resolve what the client's directory is in, such as `.` or `pr.` |
| `shoal/agents/list` | List the running agents with their turn state |
| `shoal/agents/interrupt` | Cancel a space's running turn, keeping its agent running |
| `shoal/threads/list` | List a space's threads, or those of the spaces the caller controls |
| `shoal/threads/inbox` | Read the threads that wait for the user |
| `shoal/threads/show` | Read a thread with its posts and edits |
| `shoal/threads/open` | Open a thread, such as a request on code |
| `shoal/threads/post` | Post in a thread, with code, edits, files, choices, a surface or an answer |
| `shoal/threads/resolve` | Resolve a thread |
| `shoal/threads/await_post` | Wait for the other side's next post |
| `shoal/threads/reopen` | Reopen a resolved thread |
| `shoal/threads/forward` | Hand the caller's role in a thread to another space |
| `shoal/threads/invite` | Bring spaces into a thread as participants |
| `shoal/threads/link` | Hear a thread's new posts in a space |
| `shoal/threads/unlink` | Stop hearing them |
| `shoal/threads/switch` | Choose the thread a space's edits are for |
| `shoal/threads/current` | Read the thread a space's edits are for |
| `shoal/threads/add_edits` | Put edits into a thread |
| `shoal/threads/remove_edits` | Take edits out of a thread |
| `shoal/edits/list` | List the edits Shoal attributed in a worktree |
| `shoal/edits/diffs` | Read those edits with their lines |
| `shoal/edits/claim` | Make edits the caller's own |
| `shoal/edits/unclaim` | Make edits someone else's |
| `shoal/approvals/list` | List pending approval requests |
| `shoal/approvals/show` | Read an approval request |
| `shoal/approvals/approve` | Approve a request, editing a proposal's title and body |
| `shoal/approvals/deny` | Deny a request, with a reason or as a duplicate |
| `shoal/approvals/escalate` | Pass a request to the next party above |
| `shoal/approvals/withdraw` | Withdraw a request the caller's space made |
| `shoal/alerts/list` | List alerts, marking those it shows read |
| `shoal/alerts/send` | Send an alert up, to a space or to several, with files |
| `shoal/alerts/clear` | Clear the user's alerts |
| `shoal/alerts/withdraw` | Withdraw an alert before it is read |
| `shoal/progress/show` | Read a space's status line, steps and blockers |
| `shoal/progress/set_status` | Set or clear a space's status line |
| `shoal/progress/set_steps` | Replace a space's plan |
| `shoal/progress/add_blocker` | Record what blocks a space or a step |
| `shoal/progress/remove_blocker` | Remove a blocker |
| `shoal/assignments/done` | Record that a space's work is finished |
| `shoal/assignments/undo_done` | Withdraw that record |
| `shoal/sleep/set` | Put a space's agent to sleep, set its timer, or wake it |
| `shoal/assignments/ready` | Mark a space's linked items, or the space, ready for review |
| `shoal/assignments/unready` | Withdraw those marks |
| `shoal/items/link` | Link an issue, PR or CI run to a space |
| `shoal/items/unlink` | Unlink a space's items |
| `shoal/items/list` | Search a repository's issues or PRs |
| `shoal/items/close`, `reopen` | Close or reopen an issue or PR |
| `shoal/items/edit` | Change an issue's or PR's title, description, labels, assignees and milestone, and a PR's base, reviewers and draft state |
| `shoal/issues/open` | Open an issue |
| `shoal/issues/edit_blockers`, `edit_sub_issues` | Change an issue's blockers and sub-issues |
| `shoal/prs/update` | Bring a PR's branch up to date with its base |
| `shoal/prs/review` | Submit a forge review of a PR |
| `shoal/prs/reviewers` | List who a PR can ask for a review |
| `shoal/ci/list` | List the newest CI runs of a branch or a PR's head |
| `shoal/ci/start` | Start a workflow run on a branch |
| `shoal/ci/act_on_run` | Rerun or cancel a CI run |
| `shoal/ci/act_on_checks` | Rerun or cancel the checks on a PR's head |
| `shoal/ci/approve` | Approve runs that wait for approval |
| `shoal/leases/acquire_port`, `release_port`, `ports`, `port_catalog` | Reserve, release and list a space's ports |
| `shoal/leases/acquire_resource`, `release_resource`, `resources`, `resource_catalog` | Lease, release and list resource permits |
| `shoal/leases/acquire_simulator`, `release_simulator`, `simulators`, `simulator_devices`, `simulator_catalog`, `simulator_history` | Lease, release and list simulators |
| `shoal/leases/acquire_containers`, `release_containers`, `containers`, `container_catalog` | Start, stop and list a space's containers |
| `shoal/leases/acquire_secret`, `release_secret`, `secret_catalog` | Grant and release secrets |
| `shoal/leases/acquire_hold`, `release_hold`, `holds` | Keep a space from cleanup |
| `shoal/threads/hold`, `release` | Keep a thread whatever its holders |
| `shoal/subscriptions/subscribe` | Follow records as they change |
| `shoal/subscriptions/unsubscribe` | Stop following them |

The OpenRPC description gives each method's parameters, result and the
`shoal-client` operation it calls.

### Values

- Selectors are strings, such as `s12/t3`. IDs are opaque strings.
- A space parameter also takes `.`, `..` or `s.`, which name the space the
  client's working directory is in, as `shoal rpc` resolves it from the
  directory it runs in.
- A 64-bit integer, such as a post's `id`, is a decimal string, so every
  language keeps it exact. Counts and other integers are numbers.
- Timestamps are Unix seconds.
- A field without a value is left out.
- A choice is a snake-case string, and an object of one of several kinds
  carries its `kind`. Some records still differ, such as a resolved
  thread's `outcome: "false-positive"`; the OpenRPC description gives each
  one's exact values.

### Errors

| `error.code` | Means |
| --- | --- |
| -32700 | The body is not JSON, or a header is malformed |
| -32600 | The message is no valid request, or its ID is pending |
| -32601 | No such method |
| -32602 | The parameters are not an object, or not the method's |
| -32603 | The method failed unexpectedly, a bug to report |
| -32002 | A request came before `shoal/initialize` |
| -32800 | The request was cancelled |
| 1 | Shoal failed the request |

For code 1, `error.data.code` says what failed, such as `not_found`,
`scope_denied` or `protocol_mismatch`. `busy` says a lease waits for
capacity. `error.data.details` carries what a
client acts on: the approval request of `approval_pending` or
`approval_denied`, the machine of `held`, the spaces of `scope_denied`. Act
on the code, never on the message.

### Cancel

`$/cancelRequest` with the request's ID in `params.id` cancels it:

- A request that waits its turn or a read, such as `await_post`, answers
  with -32800.
- A request that changes something runs to its end once it started, and
  answers with its result or error.
- An unknown or answered ID is ignored, and the notification has no reply.

A connection that closes cancels what it can. A write it closed during may
have run, so check before repeating it.

### Subscriptions

`shoal/subscriptions/subscribe` takes `topics`, such as `["spaces",
"threads"]`, and answers with the subscription's ID on this connection.
Updates follow as `shoal/subscriptions/update` notifications that name it:

- `snapshot`, first, with every record, and again with `resynced` after the
  daemon restarted; a record it lacks was removed meanwhile;
- `changed`, with a record as it is now;
- `removed`, with a record's key;
- `ended`, with the failure, after which none follow.

Each record of a snapshot or change carries its `key`, the `kind` and opaque
`id` that a later change or removal names again. Records are those
[Follow changes](#follow-changes) describes. A space's
record gives its running agent's `turn`, as the space counts them, and the
`thread` the agent works for.

### Interrupt

`shoal/agents/interrupt` cancels the turn the space's agent runs. The agent
keeps running and waits for its next prompt. Pass `expected`, with the
`thread` and `turn` values of the space record's `agent`, unchanged, to
interrupt that turn only:
when the agent has moved to another thread or started another turn, the
request fails with `not_found` and leaves the agent running. Stopping the
agent and cancelling a request are separate.
`shoal/subscriptions/unsubscribe` stops one, and no update follows its
reply. After reconnecting, subscribe again for a fresh snapshot.

### Generated bindings

Shoal generates Python and Lua bindings from the OpenRPC description. Each
method is a function at `<subject>.<operation>`. It takes the entity it acts
on first and its other parameters by name, and sends one request through the
request function of the runtime it runs on. These calls send the same request,
`shoal/threads/post` with `{"thread": "s12/t3", "text": "Looks good!"}`:

```python
shoal.rpc.threads.post("s12/t3", text="Looks good!")
```

```lua
api.threads.post("s12/t3", { text = "Looks good!" })
```

Every enumerated value has a name that keeps its wire spelling: in Python a
string enum such as `shoal.rpc.types.ThreadKind.REQUEST`, in Lua a constant
such as `constants.threads.kind.REQUEST`. Failure codes are
`FailureCode.NOT_FOUND` in Python and `constants.errors.NOT_FOUND` in Lua,
and the events a subscription reports `Event.SPACE_CHANGED` and
`constants.events.SPACE_CHANGED`. `PROTOCOL` is the version
`shoal/initialize` names.

In Python, a call returns frozen dataclasses and raises
`shoal.rpc.RpcError`, whose `code` is the failure's code and whose `details`
carry what a client acts on. A 64-bit integer is an `int`. Calls go through
one `shoal rpc` process per working directory and scope, which the package
starts on the first call and ends when the program exits:

```python
from shoal import rpc
from shoal.rpc import threads
from shoal.rpc.types import Topic, UpdateChanged

opened = threads.open(name="Check the retry limit", body="Is 5 enough?", to="s12")
with rpc.follow([Topic.THREADS]) as updates:
    for update in updates:
        if isinstance(update, UpdateChanged) and update.record.record.id == opened.id:
            print(update.record)
            break

waiting = rpc.start(threads.await_post, opened.selector, after=opened.posts[-1].id)
waiting.cancel()
```

`follow` iterates over a subscription's updates until `close`, or the end of
the `with` block, unsubscribes. An `ended` update raises its failure. `start`
returns a `Call` without waiting: `result()` waits for the reply, and
`cancel()` asks Shoal to drop the request. A cancelled read raises `RpcError`
with `rpc_code` `rpc.REQUEST_CANCELLED`, and a write that already started
returns its outcome.

When the process ends, a write in flight raises `rpc.Disconnected`, since it
may have run: read what it changes before repeating it. A read goes again on
a new process, and a subscription resumes with a snapshot marked `resynced`.
`rpc.Session` runs another command or working directory, and
`rpc.install(session.request)` sends every later call through it. A runtime
of your own passes its request function to `rpc.install`. The function takes
the method, the params as a dict and, for a subscription, the notification's
method with a handler of its params, and the keyword `write`, true for a
method that changes something. It returns the result or raises
`shoal.rpc.ResponseError`.

In Lua, `require("shoal.generated.methods")` returns a function that binds
the methods to a runtime. Its `request(method, params, decode, callback,
notification)` sends the request and passes the error and result through
`decode`, which turns a failure into a table with `code`, `message`,
`details` and `rpc_code`. Given a callback, `request` calls it once with
what `decode` returns, `(err, result)`. A call returns what `request`
returns. A 64-bit integer stays an exact decimal string. The
[Lua library](#lua) is the runtime Shoal ships.

## Python

A Python script uses Shoal through the package `shoal`, which runs the CLI
with `--json` and reads what it prints as typed values. It never speaks the
daemon's protocol, so the CLI's rules, scope and approvals apply as they do in
a terminal. A call from an agent acts as that agent, and one from the user's
own terminal as the user.

```python
import shoal

space = shoal.status("s3")
shoal.view("ci2765")
```

The daemon installs the package of its release in `<state>/python/shoal` when
it starts and before each agent launch. An agent's launch puts that directory
last on its `PYTHONPATH`, and so does a shell that loads `shoal shell init`.
Elsewhere, put the directory that `shoal python path` prints on `PYTHONPATH`.
The package runs on Python 3.9 and later.

Each command is a function at its path, and a group that runs on its own, such
as `shoal.release()`, is called as one. Positional arguments stay positional,
and each flag is a keyword argument of the flag's name: a repeatable flag takes
a list and a switch a bool. The package omits hidden flags.

A call returns frozen dataclasses: an optional field reads as `None`, a closed
set of values is a `Literal`, and each variant of a choice is a class of its
own, told apart with `isinstance`. A command that prints lines, such as
`shoal.log()`, returns a list of them. A mode that prints what the command
runs or fetches, such as `shoal.run("test")`, returns a `shoal.Passed` with
the exit status and both streams as bytes.

Use `shoal.log(follow=True)` or `shoal.alert.list(follow=True)` to iterate
over entries as the command prints them. The first read starts the command.
The iterator raises command errors as you read. If you stop early, release
the iterator or call `close()`. Use `closing` to stop the command as soon as
you leave the block, even if you keep a reference to the stream.

```python
from contextlib import closing

with closing(shoal.log("s3", follow=True)) as entries:
    for entry in entries:
        if entry.type == "event" and entry.kind == "completed":
            print(entry.name)
            break
```

| Outcome | Raises |
| --- | --- |
| The JSON error | `shoal.ShoalError`, with its `code` and `message` |
| An approval the command waits for | `shoal.ApprovalPending`, with its `request` |
| A denied approval | `shoal.ApprovalDenied`, with its `request` when it has one |
| A request the hub holds for an offline machine | `shoal.Held`, with what it holds |
| Output this release's package cannot read | `shoal.OutputMismatch`, naming both releases |

The package and the binary come from one release. A field or value the
package does not know raises `OutputMismatch` at once, which names the
package's release and the binary's `shoal --version`.

### Moved to shoal.rpc

The package is moving to [`shoal.rpc`](#generated-bindings), which calls
the public API over one session. A command's function goes once a public
method covers what it does:

| Was | Now |
| --- | --- |
| `shoal.thread.list(space=...)` | `shoal.rpc.threads.list(space=...)` |
| `shoal.thread.open(name, body=...)` | `shoal.rpc.threads.open(name=name, body=...)` |
| `shoal.thread.resolve(t, "fixed")` | `shoal.rpc.threads.resolve(t, outcome=Outcome.FIXED)` |
| `shoal.thread.resolve(t, undo=True)` | `shoal.rpc.threads.reopen(t)` |
| `shoal.thread.forward(t, space=s)` | `shoal.rpc.threads.forward(t, to=s)` |
| `shoal.thread.invite(t, s1, s2)` | `shoal.rpc.threads.invite(t, spaces=[s1, s2])` |
| `shoal.thread.switch(t)` | `shoal.rpc.threads.switch(thread=t)` |
| `shoal.thread.switch()` | `shoal.rpc.threads.current()` |
| `shoal.thread.add(t, "12")` | `shoal.rpc.threads.add_edits(t, edits=["12"])` |
| `shoal.thread.remove(t, "12")` | `shoal.rpc.threads.remove_edits(t, edits=["12"])` |
| `shoal.edits()` | `shoal.rpc.edits.list()` |
| `shoal.edits.claim("12", thread=t)` | `shoal.rpc.edits.claim(["12"], thread=t)` |
| `shoal.edits.unclaim("12")` | `shoal.rpc.edits.unclaim(["12"])` |
| `shoal.approvals()` | `shoal.rpc.approvals.list()` |
| `shoal.approvals("ap2")` | `shoal.rpc.approvals.show("ap2")` |
| `shoal.approvals("ap2", approve=True)` | `shoal.rpc.approvals.approve("ap2")` |
| `shoal.approvals("ap2", deny=True, reason=r)` | `shoal.rpc.approvals.deny("ap2", reason=r)` |
| `shoal.approvals("ap2", escalate=True)` | `shoal.rpc.approvals.escalate("ap2")` |
| `shoal.approvals.withdraw("ap2")` | `shoal.rpc.approvals.withdraw("ap2")` |
| `shoal.alert.clear()` | `shoal.rpc.alerts.clear()` |
| `shoal.alert.withdraw(7)` | `shoal.rpc.alerts.withdraw(7)` |
| `shoal.send("Done")` | `shoal.rpc.alerts.send(text="Done")` |
| `shoal.send("s3", "Done")` | `shoal.rpc.alerts.send(text="Done", to=RecipientsSpace(space="s3"))` |
| `shoal.send("s", "Done")` | `shoal.rpc.alerts.send(text="Done", to=RecipientsSpaces(spaces=[...]))`, the members `spaces.resolve_set(["s"])` gives |
| `shoal.send("Done", wake=True)` | `shoal.rpc.alerts.send(text="Done", wake=True)` |
| `shoal.send(t, "Yes", attach=[f])` | `shoal.rpc.threads.post(t, text="Yes", attach=[NewFile(path=f)])` |
| `shoal.send(t, "Pick", choice=[a, b])` | `shoal.rpc.threads.post(t, text="Pick", offer=OfferChoices(choices=[a, b]))` |
| `shoal.send(t, "Yes", wait=True)` | `post`, then `shoal.rpc.threads.await_post(t, after=posted.posts[-1].id)` |
| `shoal.progress("Testing")` | `shoal.rpc.progress.set_status(status="Testing")` |
| `shoal.progress(steps=True, stdin=plan)` | `shoal.rpc.progress.set_steps([NewStep(name="Test", state=StepState.PENDING)])` |
| `shoal.progress(add_blocker="i42", reason=r)` | `shoal.rpc.progress.add_blocker("i42", reason=r)` |
| `shoal.progress()` | `shoal.rpc.progress.show()` |
| `shoal.done(summary=s)` | `shoal.rpc.assignments.done(summary=s)` |
| `shoal.done(undo=True)` | `shoal.rpc.assignments.undo_done()` |
| `shoal.sleep()` | `shoal.rpc.sleep.set(SleepModeTurn())` |
| `shoal.sleep(undo=True)` | `shoal.rpc.sleep.set(SleepModeAwake())` |
| `shoal.sleep(for_="20m")` | `shoal.rpc.sleep.set(SleepModeTurn(timer=WakeTimer(at=int(time.time()) + 1200)))` |
| `shoal.ready()` | `shoal.rpc.assignments.ready()` |
| `shoal.ready("pr12")` | `shoal.rpc.assignments.ready(items=ItemsOne(item="pr12"))` |
| `shoal.ready(undo=True)` | `shoal.rpc.assignments.unready()` |
| `shoal.ready(undo=True, draft=True)` | `shoal.rpc.assignments.unready(draft=True)` |
| `shoal.link("pr12", "assigned")` | `shoal.rpc.items.link("pr12", relation=Relation.ASSIGNED)` |
| `shoal.link("i42", "assigned", yes=True)` | `shoal.rpc.items.link("i42", relation=Relation.ASSIGNED, share=True)` |
| `shoal.unlink("pr", "related")` | `shoal.rpc.items.unlink(Relation.RELATED, items=ItemsEvery(of=LinkKind.PR))` |
| `shoal.acquire.port("web")` | `shoal.rpc.leases.acquire_port("web")`, a `PortOutcomeReserved` or `PortOutcomeSuggested` |
| `shoal.acquire.resource("devices", queue=True)` | `shoal.rpc.leases.acquire_resource("devices", queue=True)`, asked again while it raises `busy` |
| `shoal.acquire.sim(clean=True, reason=r)` | `shoal.rpc.leases.acquire_simulator(clean=True, reason=r)` |
| `shoal.acquire.containers()` | `shoal.rpc.leases.acquire_containers()` |
| `shoal.acquire.secret("token", reason=r)` | `shoal.rpc.leases.acquire_secret("token", reason=r)` |
| `shoal.acquire.hold(name="keep", reason=r)` | `shoal.rpc.leases.acquire_hold("keep", reason=r)` |
| `shoal.acquire.hold(thread="s3/t2")` | `shoal.rpc.threads.hold("s3/t2")` |
| `shoal.release.port("web")`, and the other kinds alike | `shoal.rpc.leases.release_port("web")` |
| `shoal.release.resource("devices", name="a")` | `shoal.rpc.leases.release_resource("devices", name="a")` |
| `shoal.release.resource("devices")` | `shoal.rpc.leases.release_resource("devices", name=lease.name)` for each lease of `devices` in `shoal.rpc.leases.resources().leases` |
| `shoal.release.hold(thread="s3/t2")` | `shoal.rpc.threads.release("s3/t2")` |
| `shoal.history.sim()` | `shoal.rpc.leases.simulator_history()` |
| `shoal.link("s3/t2", "related")` | `shoal.rpc.threads.link("s3/t2")` |
| `shoal.issue.ls("crash", label=["bug"])` | `shoal.rpc.items.list(ItemKind.ISSUE, text="crash", labels=["bug"])` |
| `shoal.pr.ls()` | `shoal.rpc.items.list(ItemKind.PR)` |
| `shoal.issue.open(title=t, body=b, link=True)` | `shoal.rpc.issues.open(t, body=b, link=True)` |
| `shoal.issue.close("42")`, and `reopen` and `shoal.pr`'s alike | `shoal.rpc.items.close("i42")` |
| `shoal.issue.edit("42", title=t, add_label=[l])` | `shoal.rpc.items.edit("i42", title=t, add_labels=[l])` |
| `shoal.issue.edit("42", add_blocker=["i7"])` | `shoal.rpc.issues.edit_blockers("i42", add=["i7"])` |
| `shoal.issue.edit("42", add_sub_issue=["i43"])` | `shoal.rpc.issues.edit_sub_issues("i42", add=["i43"])` |
| `shoal.pr.edit(base="main", no_draft=True)` | `shoal.rpc.items.edit("pr.", base="main", draft=False)` |
| `shoal.pr.update(method="rebase")` | `shoal.rpc.prs.update("pr.", method=UpdateMethod.REBASE)` |
| `shoal.pr.review(approve=True, body_file=f)` | `shoal.rpc.prs.review("pr.", verdict=ReviewVerdict.APPROVE, body=text)` |
| `shoal.pr.reviewers()` | `shoal.rpc.prs.reviewers("pr.")` |
| `shoal.ci.ls(pr=12)` | `shoal.rpc.ci.list(pr="pr12")` |
| `shoal.ci.ls(branch="main", workflow="ci.yml")` | `shoal.rpc.ci.list(branch="main", workflow="ci.yml")` |
| `shoal.ci.run("ci.yml", input=["level=full"])` | `shoal.rpc.ci.start(workflow="ci.yml", inputs={"level": "full"})` |
| `shoal.ci.rerun("2765", failed=True)` | `shoal.rpc.ci.act_on_run("ci2765", action=CiAction.RERUN, failed=True)` |
| `shoal.ci.cancel(pr=12, check=["test"])` | `shoal.rpc.ci.act_on_checks(action=CiAction.CANCEL, pr="pr12", checks=["test"])` |
| `shoal.ci.approve(pr=12)` | `shoal.rpc.ci.approve(pr="pr12")` |

`Outcome`, `NewFile`, `NewStep`, `StepState`, `WakeTimer`, the
`Recipients`, `Offer`, `SleepMode` and `Items` classes, `Relation`,
`LinkKind`, `ItemKind`, `UpdateMethod`, `ReviewVerdict` and `CiAction`
come from `shoal.rpc.types`. An issue, PR or CI function's number becomes
the item's selector, such as `i42` or `ci2765`, or `pr.` for the PR of the
working directory.
`attach=["shot.png#Login"]` becomes
`attachments=[AttachmentInput(path="shot.png", alt="Login")]`, and
`repo=` becomes `repository`, which takes a registered repository's
selector, such as `r3`, OWNER/NAME or a URL. An acquisition or issue that
waits for an approval raises `RpcError` with
`approval_pending` and the request in `details`; one that waits for
capacity raises `busy`, and asking again with `queue=True` keeps its place.
A release without a name, which freed every lease of a kind or of a
pool, lists the leases and releases each. An agent's turn-final message,
`send(in_chat=True)`, stays with the CLI, since a script has no turn. Where a function took `pr=` or
`issue=` to name a space, name the space itself, such as `s12`, or `.` for
the one the working directory is in. Read a body file in Python and pass
its text as `body`.

## Lua

The Lua library `shoal` calls Shoal's [JSON-RPC](#json-rpc) API from an
editor, a terminal or a script. It is pure Lua that runs on Lua 5.1 and
LuaJIT, and loads without Neovim, Rex or any other host. Loading it, setting
it up and parsing selectors open no connection; the first call does.

### Load it

`shoal lua path` installs the library of the release that runs it and prints
its runtime directory, such as `~/.local/state/shoal/lua/0.28.7`. Each
release has its own directory, so a host that asks the `shoal` it runs gets
that release's files after an upgrade or a downgrade. The modules are below
`lua/`, where Neovim's runtime path looks for them. With `--json`, the
command also prints the `package_path` entries for other hosts.

```lua
local runtime = vim.trim(vim.fn.system({ "shoal", "lua", "path" }))
vim.opt.runtimepath:prepend(runtime)
```

```lua
package.path = runtime .. "/lua/?.lua;" .. runtime .. "/lua/?/init.lua;" .. package.path
```

### Calls

Functions are grouped by subject under `require("shoal")`, as in the
[generated bindings](#generated-bindings). A call that acts on one entity
takes it first, as a selector or its [reference](#selectors); other inputs
go by name in a table, and a list takes its filters there. The callback
comes last and receives `(err, result)`:

```lua
local shoal = require("shoal")

shoal.spaces.list({}, function(err, spaces)
    if err then
        print(err.message)
        return
    end
    print(#spaces)
end)
shoal.threads.post("s12/t3", { text = "Looks good!" }, function(err) end)
```

Inside `shoal.async`, a call without a callback waits for its result and
returns it. A failure raises and stops the coroutine, so the next call never
runs. `shoal.async(fn, on_error)` passes the failure to `on_error` once;
without one, the error handler of `shoal.setup`, else the host, reports it.
Lua 5.1 cannot wait inside `pcall`, so catch a failure with `shoal.pcall`:

```lua
shoal.async(function()
    local threads = shoal.threads.list({ space = "s12", state = "open" })
    local ok, err = shoal.pcall(shoal.threads.show, "s12/t3")
    print(#threads.threads, ok or err.code)
end)
```

A call without a callback outside such a coroutine raises `needs_callback`.
Callbacks run on the host's event loop, and what a callback raises reaches
the error handler.

### Errors

A failure is a table with a `code`, a `message` and the `details` a program
acts on. A server's failure keeps its code, such as `not_found`, and its
`rpc_code`. `shoal.errors` names the server's codes under `server` and the
library's own:

| Code | Means |
| --- | --- |
| `cancelled` | The server confirmed a cancellation |
| `closed` | The client or transport was closed |
| `disconnected` | The `shoal rpc` session ended or could not start |
| `invalid_argument` | An option, event or argument is unknown or malformed |
| `needs_callback` | A call ran without a callback outside `shoal.async` |
| `not_one` | `:one()` found no single member |
| `unsupported` | The host lacks what the call needs, such as a transport |

### Cancel

A call with a callback returns its request. `request:cancel()` asks the
server to cancel it. The callback still runs once: with the outcome, since a
change that started runs to its end, or with `cancelled` once the server
confirms. `shoal.async` returns a task, and `task:cancel()` cancels the call
it waits for and stops it without a report.

### Selectors

`shoal.selectors.parse("s12/t3")` checks the syntax only, without a
connection. It returns a reference such as `{ kind = "thread", number = "3",
owner = "s12" }`, or `nil` and the reason. The number stays an exact string,
and an unqualified selector such as `t3` has no `owner`. A reference goes
wherever its selector does, and grants no access.

`shoal.selectors.resolve` reads what one selector or a set names, such as
`s12/t3` or `s12/t:open`, and returns a collection: `members`, the `total`
across pages, the `next` cursor and the `partial` sources that listed only
their newest members. Each member has its `selector` and `entity`, whose
`kind` tells its type. A selector without an owner belongs to `space`, else
to the caller's space. `:one()` returns the only member, and raises
`not_one` for none, several, a member on another page or a partial result.
A missing or hidden target fails with the server's code.

```lua
shoal.async(function()
    local member = shoal.selectors.resolve("s12/t3"):one()
    print(member.entity.kind)
end)
```

### Subscriptions and events

`shoal.subscriptions.subscribe({ topics = { "spaces", "threads" } }, fn)`
calls `fn(err, event)` with a snapshot, then each change and removal, as
[Subscriptions](#subscriptions) describes. `event.kind` is `snapshot`,
`changed` or `removed`. A snapshot after a reconnect replaces what came
before. A failure ends it.

`shoal.on(name, handler)` builds automation on those subscriptions.
`shoal.events` lists the names: each kind of record `changed` or `removed`,
such as `thread.changed`, and `approval.requested` for a new approval
request. The handler receives the record's value and its key; a removal
passes the last value known. An unknown name raises.

```lua
shoal.on("approval.requested", { initial = true, id = "approvals" }, function(approval)
    vim.notify("Approval requested: " .. approval.key)
end)
```

A handler starts silently, from the records as they are. With
`initial = true`, it receives each matching record that exists already,
once. Registering again with the same `id`, as a reloaded configuration
does, replaces the earlier handler.

After a reconnect, the library compares the fresh snapshot with the records
it knew and calls handlers only for what differs, removals included. It
recovers the current state, not the changes made while the session was
down.

Both return a handle whose `:close()` stops it. Listeners of the same topics
in one client share one subscription, which ends with its last listener.

### Actions

Actions show the host's native UI. Each works as a keymap callback: without
a callback, it does its default and reports a failure.

| Action | Does |
| --- | --- |
| `shoal.spaces.pick(opts)` | Pick a space, then attach to it |
| `shoal.spaces.attach("s12")` | Show a space's agent |
| `shoal.threads.pick(opts)` | Pick a thread, then open it |
| `shoal.inbox.open()` | Show the threads that wait for the user |

With a callback, a picker passes the item picked instead. Data calls such as
`shoal.spaces.list` never prompt.

```lua
vim.keymap.set("n", "<leader>ss", shoal.spaces.pick)
vim.keymap.set("n", "<leader>st", function()
    shoal.threads.pick({ state = "open" }, function(err, thread)
        if thread then
            print(thread.selector)
        end
    end)
end)
```

A picker of your own uses the data calls:

```lua
shoal.async(function()
    local listing = shoal.threads.inbox()
    vim.ui.select(listing.threads, {
        format_item = function(thread) return thread.selector .. " " .. thread.name end,
    }, function(thread)
        if thread then
            shoal.threads.post(thread.selector, { text = "On it." }, function() end)
        end
    end)
end)
```

### Setup and clients

`require("shoal")` works with the host's defaults. `shoal.setup(opts)`
configures the default client: `transport`, `on_error`, and each option the
host adds, such as `editor`. It refuses an unknown option. Setting up again
with the same transport keeps the client with its subscriptions and
handlers. Another transport closes the earlier client with its handles, and
late replies never reach the new one. Module functions, and keymaps that
hold them, always call the current default.

`shoal.new({ transport = t })` makes a client of its own with the same
functions. Its requests, handlers and subscriptions stay apart from every
other client's, and `client:close()` releases them and closes its transport.
Give each client its own transport.

### Hosts and transports

An application that hosts the library registers itself before user code
loads it:

```lua
require("shoal.host").set({
    transport = function() return my_transport() end,
    schedule = vim.schedule,
    report = function(err) vim.notify(tostring(err), vim.log.levels.ERROR) end,
    ui = { select = ..., attach = ..., open_thread = ..., open_inbox = ... },
    options = { editor = function(value) return type(value) == "table", "must be a table" end },
    modules = { editor = require("my.editor") },
})
```

`schedule` runs callbacks where they may call the host's API. `ui` holds the
hooks the actions call: `select(items, { prompt, format }, on_choice)`,
`attach(space, done)`, `open_thread(thread, done)` and
`open_inbox(listing, done)`. `options` validates and applies each option of
`shoal.setup` it names, and `modules` adds modules, such as `shoal.editor`,
whose names may not clash with the library's. A missing capability fails
with `unsupported`.

A transport has three methods:

- `transport:request(method, params, callback)` sends a request and calls
  `callback(err, result)` once, with the JSON-RPC error object or a failure
  of its own. It returns a handle whose `:cancel()` sends `$/cancelRequest`
  for that request.
- `transport:subscribe(topics, callback)` subscribes and calls
  `callback(err, update)` with each update until its handle's `:close()`,
  which unsubscribes. After a reconnect it subscribes again, which brings a
  fresh snapshot.
- `transport:close()` releases what the client used. A host that shares one
  session among clients gives each its own transport.

A transport over a connection the host initialized already, such as Neovim's
LSP client, skips `shoal/initialize`.

`require("shoal.stream").new(adapter)` is a transport over one persistent
`shoal rpc` session. It frames the messages, initializes each connection
before other requests and subscribes again after a reconnect. The adapter
keeps the I/O and the process: `connect(on_data, on_closed)` returns
`{ write = fn(bytes), close = fn() }`, and `encode` and `decode` convert
JSON, leaving out nulls and writing an empty table as an object. With luv,
as in Neovim:

```lua
local uv = vim.uv
local transport = require("shoal.stream").new({
    client = "my-plugin",
    encode = vim.json.encode,
    decode = function(text) return vim.json.decode(text, { luanil = { object = true } }) end,
    connect = function(on_data, on_closed)
        local stdin, stdout = uv.new_pipe(), uv.new_pipe()
        local process = uv.spawn("shoal", { args = { "rpc" }, stdio = { stdin, stdout, nil } }, function()
            on_closed("shoal rpc exited")
        end)
        if not process then
            return nil, "cannot start shoal rpc"
        end
        stdout:read_start(function(_, bytes)
            if bytes then on_data(bytes) end
        end)
        return {
            write = function(bytes) stdin:write(bytes) end,
            close = function() stdin:close(); process:kill() end,
        }
    end,
})
require("shoal").setup({ transport = transport })
```

A host whose child processes offer no pipes in both directions cannot drive
a session this way. WezTerm's documented child process functions, for
example, only run a command to its end.

## Connect

`connection` sends each request to the daemon a `Connector` names. Without a
scope token, the caller is the user. With one, the caller is that workspace's
agent, under the rules of its `shoal` commands.

An app on a machine without Shoal connects through a
[gateway](../design/gateway.md) as a device instead. `gateway::sign_in` signs
a new device in and returns a `gateway::Device`, which takes the place of a
`Connector` in every request:

- `SignIn` names the gateway's address, the app's client (its web origin or
  native app ID), the redirect the sign-in returns to and the device's name.
- A `Browser` opens the sign-in's address and gives back the address it
  returned to: a popup in a browser, the web authentication session on Apple
  platforms.
- A `Keeper` loads, keeps and forgets the device's tokens: IndexedDB in a
  browser, the Keychain on Apple platforms. It keeps a device's renewed
  tokens and forgets the device only while it still holds that one, since
  another instance of the app may have signed in or out since. It runs each load, keep and forget while no other instance of the
  app does, such as under a Web Lock in a browser. On its next start, the app builds its `Device` from what the
  keeper kept.

The device renews its tokens on its own. `Device::signed_out` tells the app
once the device was revoked or removed, and `Device::sign_out` revokes it.
The library builds for `wasm32-unknown-unknown`, where the gateway is the only
way to Shoal.

## Follow changes

`subscriptions` follows records as they change: first all of them, then each
change. A subscription names its topics, such as repositories, spaces with
their agents, the issues, PRs and CI runs spaces link, the sessions their
agents reported, open threads, pending approval requests and alerts. It
subscribes again after a daemon restart.

A subscription's spaces, their links and their sessions are those its caller
reads. Its threads, approval requests and alerts are those of the spaces the
caller controls.

A subscription can also follow the open issues and PRs of registered
repositories, each with the spaces that link it, the queued launches that
start on it and the spaces it blocks. A record for each repository says when
its items were read, and why the latest read failed, such as a missing
`user_token` for its host. Shoal reads a repository's items every 30 seconds
while anyone follows them, on the hub for every machine joined to it.

`operations` follows work the daemon runs for a request, such as the setup and
post-setup hook of a workspace that `StartWorkspace` creates. It reports the
work's steps and its processes' output lines as they come. Then it reports the
result, or a typed failure such as `setup_failed` or `hook_failed`.

## Follow an agent's session

`transcripts::events::follow_session_events` follows an agent's session as the
events the daemon parses from its files, a named session or the space's current
one. It follows it on whichever machine of the network the space runs. It
reports:

- the session, with the tool whose format its files are in;
- the events of each of the session's files, from where the follow starts it
  and then as the tool appends records, each batch with the file, the file's
  identity and the range of its records;
- the current session again whenever the space goes on in another, of any
  agent.

Each event names its file and the offset where its record starts. An app keys
what it caches by them. [Agent sessions](../design/agent-sessions.md) describes
the events.

The follow starts each file at its last page, which still grows. An app that
already read part of a file gives, in the start's `from`, the file's identity
and where it read the file to. The follow goes on from there when that lies in
the file's last page, and otherwise from that page. A request carries as many
of these as fit well within a frame, those read furthest; the client passes on
only what it had not read of the others. A batch whose start lies past where
the app read to leaves out the records between, which earlier pages
hold. A batch marked as a reset comes of a file its tool wrote anew, so the
app drops what it holds of the file.

`transcripts::events::read_session_page` reads one page of a file's earlier
events, newest first, by the file's identity and the page's number. Page k
holds the records that start between k × 256 KiB and (k + 1) × 256 KiB. An app
opens a session at its end and reads the pages before the follow's start as
its user scrolls back. A page of a file its tool wrote anew is refused.

A tool call's input and a tool result's output come whole when they are small.
A larger one comes as its first lines and its byte range in the file, or as a
file of the session that holds it. `transcripts::events::read_session_body`
streams such a body on a connection of its own, so that it never holds up the
follow. `agent_sessions::output_text` reads an output's text from its bytes.

`transcripts::follow_session` follows the session's bytes instead, unread, for
an app that parses them itself or a tool that debugs the parser. It reports
the bytes of each file, each with its path in the tool's session directory, its
offset and the file's length, from where its `FollowStart` says:

- An app that already holds part of a file gives, in `from`, the offset it
  read the file to and the file's length then. The follow sends the file from
  that offset. These offsets hold for the session the follow names, or else
  for the space's current one.
- A request carries as many offsets as fit in a frame, those read furthest.
  The follow starts each other file as if `from` left it out, and passes on
  only the bytes past the offset the app gave.
- With `tail`, the follow starts each other file at its last `tail` bytes,
  from the first line start among them. When they hold none, it starts at the
  start of the line they lie in.
- Otherwise, the follow sends the file from offset 0.

When the tool writes a file anew, the byte follow sends it again marked as a
reset. It tells that only by the file's getting shorter, never by its content.
`transcripts::read_session_file` reads an earlier range of a file's bytes, as
many as fit in a frame.

A daemon restart does not end a follow, nor does a restart of the space's
machine or the hub, which the daemon reports as `machine_unreachable`. The
follow then follows again from where it read each file to. A follow and a read
under a scope token need a token whose space reads the space, as its
[`read_any_space`](modes.md#permitted-actions) permission allows, and a follow
ends once its token is revoked.

Following an agent's session and messaging it count as your
[interaction](sleep.md#interaction) with the agent. An agent you watch and talk to from an
app stays awake as one in your terminal does. A follow that follows again on
its own is no interaction.

## Read attached files

`files::read` reads the bytes of a space's [attached file](files.md), by the
space and the file's record ID. An alert's or a post's file record gives both,
the space as its `space`. The read runs on whichever machine of the network
keeps the file's copy, and fails at once while that machine is offline. The
caller reads the space that keeps the file, or a thread the file was posted in.

## Open demos

`demos::open_stream` opens a stream to a running [demo](demos.md) of a space, by
the space and the demo's name, on whichever machine of the network runs it. It
returns the demo. Its connection then carries the demo's bytes both ways until
either side closes it:

- for a `server` or `web` demo, those of one TCP connection to the demo's port;
- for a `simulator` demo, those of one TCP connection to its
  [viewer](demos.md#simulator-viewer), which the first stream starts.

The app serves the stream from a local port, which its web view points at. The
listed demo's `viewer` names the `tool` the app speaks to, and gives its `port`
and `url` once it runs. On a phone, ask serve-sim for H.264 or a smaller frame:
full-resolution MJPEG is slow there.

`demos::open_terminal` opens a terminal demo's stream, an attach to the demo's
place on its machine. That machine shows the place on a terminal it makes, at
the size and `TERM` the app gives, and sends what the terminal shows. The app
sends keys and resizes, and renders the bytes in its own terminal emulator.

Shoal refuses a stream to a simulator demo whose viewer is off, and a scoped
caller's stream to a demo outside its scope. A scoped caller's stream ends once
its token is revoked.

## Settings

`apps::config` reads the app's own settings: its
[`[apps.<name>]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#apps)
table as every layer resolves it. It resolves it for a space, a repository or
the global config alone. A scoped caller
reads the config of its own repository and of the spaces its scope reaches.

## App store

An app keeps what it writes itself, such as its layouts or exports, in the app
store. `apps::write`, `read`, `list` and `delete` act on its entries. Each
entry sits under a key of the app's own, such as `layout/main`, and holds bytes
with a content type. An app stores its settings as `application/json`.

An entry is either shared across your machines and devices, or one device's
own. Shoal keeps the entries in its state directory, reached only through the
protocol, and never reads their bytes. The
[`[machine.app_store]`](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#app-store)
limits cap each entry and each app's entries in all.

### Revisions

Each change gives an entry a new revision. A write or deletion names the
revision it replaces, or none for a new entry. Once another change took the
entry past that revision, the daemon refuses the request with
`stale_revision`, which `apps::stale` tells. So two devices never overwrite
each other unseen.

### Watches

`apps::Watch` follows the entries under a key prefix: first all of them, then
each one written or deleted. It reports all of them again after a daemon
restart. A watch of shared entries also starts again with all of them when its
link to the hub breaks off.

### Entries and the hub

Without a [hub](network.md), the daemon keeps every entry itself. Once it becomes
the hub, the same entries are the hub's.

A machine that joined a hub keeps its own entries, and reaches the shared ones
on the hub through its daemon. That daemon sends the hub the requests and
writes of shared entries and relays its answers, an entry's bytes on a byte
stream of its link. The shared entries a machine held before it joined stay in
its state directory, out of reach while it is a member.
