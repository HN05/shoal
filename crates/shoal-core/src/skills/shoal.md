---
name: shoal
description: What Shoal's commands do, for agents in a Shoal space and for sessions outside one — start and coordinate agents, open, change, watch and review issues and PRs, mark work ready, ask the user, hand back files, finish with `shoal done`, sync the default branch, create workspaces without an agent, and reserve ports, simulators, containers, resource permits and secrets.
---

# Shoal

This skill says what Shoal's commands do, so that an agent can choose and run
them. `shoal <command> --help` lists every flag.

Commands print JSON and never prompt when `SHOAL_OUTPUT=json`. Shoal sets it
for the agents it launches. Elsewhere, pass `--json`.

## Spaces and scope

A space can have a repository, a worktree and a branch. A workspace has its
own worktree and branch; a space without a worktree has neither. Spaces form a
tree, and each has at most one parent.

An agent Shoal launches reads every space and controls its own space and the
spaces below it. A command that only reads a space, such as `status`, `diff`
or `view --space`, needs to read it. One that acts on a space or changes it
needs to control it. Its `read_any_space`
[permission](#permitted-actions) decides which other spaces it reads, and
`control_any_space` which it acts on: `direct` at once, `propose` once an
approval of the command lets it reach the space it names, `deny` never. A
refusal to act on a space it reads names the space's coordinator to ask
instead.
Only the user's own terminal is unscoped. A master session is a space without
a repository, which `shoal start --mode orchestrate` starts in `root_dir`.
That mode holds `control_any_space` at `direct`.

Space commands such as `status`, `log`, `progress`, `done`, `stop` and
`set` default to your own space even after you change directories.
Worktree commands use the innermost managed worktree containing your
directory. These include `run`, worktree `diff`, `conflicts`, `edit`,
`setup`, `refresh`, `branch base`, `branch create`, `branch rename`,
`checkpoint`, `restore --checkpoint`, `pr open`, `merge` and `unmerge`.
Outside managed worktrees, name a workspace or pick one on a terminal.
A terminal asks before an action changes the inferred worktree.

`.` names the current entity. On the user's terminal this is the workspace
whose worktree holds the directory, else the repository of the registered
checkout there, else this machine. `s.`, `r.`, `m.` and `pr.` name the
current one of a kind, and `..` the current space's parent. `shoal list`
shows each workspace's `path`. Leases need a workspace Shoal manages.

Commands name entities by selectors: a kind's prefix and a number, such as
`s12` for a space, `m1` a machine, `r12` a repository, `a7` an alert, `i42`
an issue, `pr42` a PR and `ci2765` a CI run. A thread or approval request
follows its space: `s3/t2`, `s3/ap4`. An issue, PR or run of another
registered repository follows it: `r12/pr42`. Output prints the prefix. Where
an argument takes one kind, a bare number is that kind's: `shoal attach 12`,
`--repo 12`, `--issue 42`. Where several fit, such as `view`, `link` and
`--add-blocker`, give the prefix. A wrong kind or a spelt-out kind, such as
`space12`, is refused with the form that fits.

A kind without a number names a set one step away: `m1/s` is the spaces on
machine 1, `s3/s` the spaces below space 3, `i42/s` the spaces working issue
42, `r12/pr` the open PRs of repository 12. Alone, a kind is every one you
read, or your repository's or space's: `pr`, `t`. `:` filters by state, `-`
negates, `,` keeps either: `m1/s:-done`, `r12/pr:failing,pending`. Steps
chain, each from the set before it: `m1/s:-done/pr` is the PRs of the spaces
on machine 1 that are not done, and `m1/pr` is `m1/s/pr`, through every space.
`//` also takes the children of each, recursively, and `..` goes up: `s3//s`
is the whole tree below space 3, `i42//i` issue 42's sub-issues at any depth,
`pr42//pr` the PRs stacked on PR 42, and `i42/..` its parent issue.
`shoal issue edit 42 --add-sub-issue i43` records a sub-issue on the forge,
and `--remove-sub-issue` drops one.
`shoal status <set>`, or one entity of any kind, prints one
status line per entity, such as `pr42  Fix login  open · checks passed`, 20 at
a time; `--after` names where the next page starts. `shoal view s12` shows an
entity's overview: its status line, then a line per relation and per section
with content, such as `/progress` or `/leases`, and `shoal view s12/leases`
shows one section; `shoal view pr42/diff --after src/a.rs` pages a diff, and
`--repo r3` reads the PR of another registered repository.

After `/`, a word names a member of each entity: a property, such as
`s:blocked/name` or `m1/memory/free`, or a section's entry, such as
`s12/files/notes.md`. A `,` between slashes names siblings, and several paths
join on each entity: `shoal view s:blocked,waiting/name,priority` and
`shoal view m/name m/memory/free` print a row per entity. Brackets keep the
members a condition holds for, in place of `:` filters:
`shoal view 'm:online/s[priority>80 & !done]/pr:failing'`,
`'m[memory/free<2GiB | paused]'`. `!` binds tightest, then `&`, then `|`;
text is quoted, and a size takes a unit such as `GiB`. An empty set prints
nothing and succeeds. Filters and brackets also follow one entity, which the
set then holds only in that state: `pr42:merged`,
`s3/review2:finished,cancelled`, `ci2765:-queued:-running` for a run that
ended.

`shoal view` shows the details of the only entity its paths reach, and a status
line per entity for several, 20 at a time. `--full` shows the details of every
one, and `--summary` a line per entity and per section. `--pick` needs a
terminal, where the user picks one. A set takes a section too, as in
`shoal view s:blocked/progress`. `--json` always gives `views`, one per entity
with its `selector`, `line` or `details`, `fields` and `sections`, beside
`total` and `next`. What cannot be read says why, the others stay, and the
command exits 1.

`shoal view <paths> --live` keeps the view current until you stop it. With
`--json`, it prints a line per `change`: a `snapshot` first, then each entity
`added`, `changed`, `moved` or `removed`, and which sources are `partial`. It
suits a script or a background command; it saves no watch and wakes no agent.

`shoal view m --schema`, of any path, lists what may follow it: properties with
their types and units, sections, steps, filters and the commands that take it,
whether or not you may run them. It reads no entity, and `--json` gives
`schemas` instead of `views`.

A command that acts on several spaces, such as `rm`, acts on every member,
after listing them and asking; pass `--yes` without a terminal. Where one space
belongs, a set of several opens a picker on a terminal and is refused
elsewhere, listing each.

Every space has a number, which `shoal list` and `shoal status` show. Select a
space by its selector or its ID, as in `shoal attach s3` or `--space 3`. An issue
or PR selects the space it is assigned to or that opened it: its URL as the
space, or `--pr` or `--issue` with its number or URL, as in
`shoal attach --pr 21`. Several such spaces open a picker on a terminal and
are refused elsewhere. A command whose `--pr` or `--issue` names the item it
acts on, such as `start` or `ci ls`, keeps that meaning. A name
never selects a space. A removed workspace has no number, so select it by its
ID.

A space may have read or write access to other worktrees, and hold them so
cleanup keeps them. `shoal worktree read w7` gives read access, `--hold`
adds a hold; `shoal worktree write w7` gives write access with a hold,
`--no-hold` leaves it out; `--reason` says why it holds it. Running either
again changes the access, and `-s` names another space. `shoal worktree
release w7` ends the access and hold. A worktree goes once no space works in
or holds it, so releasing its last hold removes it, which `shoal restore w7`
undoes, except for a replica of another machine's worktree. `shoal worktree
ls` lists each worktree's spaces, access and holds.
`shoal cd w7` moves your space into worktree 7, which it has access to, once
your turn ends; you continue there from a fork of your session. `shoal cd r`
moves it back into its repository's checkout, and `shoal cd -` back to where
it worked before.
Releasing the worktree you work in moves your space into the checkout the same way first.
`shoal start --read <space>` gives a new space read access to that space's
worktree, and `--read w7` to worktree 7. The space keeps its own directory.
Its agent tool gets each other worktree as a directory from its next start,
and `--space <space>` reads that space's diff, status, issue, PRs and CI runs.
`shoal start --write w7` starts a space that works in worktree 7 itself, which
no other space may work in. Removing the worktree ends the access and tells
the space.
`w7` names the same worktree on every machine of a network. Access to a
worktree of another machine makes a replica of it on yours: a snapshot that
keeps its own changes. A start goes to the worktree's machine, unless
`--machine` or `--in` sends it elsewhere, where it uses a replica.

## Start agents

```sh
shoal repo ls
shoal start https://github.com/owner/repo/issues/34 --agent claude
shoal start my-project --branch fix-login --agent codex
shoal start my-project --branch fix-ui --base fix-login --agent claude
shoal start my-project --mode plan --issue 42 --agent claude
shoal start --issue 43 --agent claude
shoal start my-project --branch api-part --agent codex --prompt "Move the API client into its own crate"
shoal start --issue 42 --prompt "Focus on the migration"
shoal start --mode chat --prompt - < task.md
shoal start --in 3 --agent claude
shoal contribute https://github.com/other/repo/issues/12 --agent claude
```

`shoal start` takes a registered repository and a branch, or the URL of an
issue, PR, CI run or branch. A repository is selected by its number, which
`shoal repo ls` shows, or its name, as in `--repo r3`. `--pr` takes a PR's number or URL, and `--ci` a
run's.

Give the agent a task with `--prompt TEXT` or read it from standard input
with `--prompt -`. The first message starts with any issue, CI run or PR
you name, then your task, then the mode's instructions. A reviewer gets the
review request before your task. With `--prompt`, Shoal forwards arguments
after `--` unchanged, as in `shoal start -a codex --prompt "Check the docs" -- --search`.
Without `--prompt` on an issue, PR or CI run, Codex CLI takes the words
before the first forwarded option as the task.

An issue or PR comes whole, with its comments, reviews and checks as
`shoal view` shows them. Shoal reports every later change, so the agent needs
no `shoal view` of it. A run starts in the workspace of its PR or branch.
A run on the default branch or a tag starts in a space without a worktree
named after it. The space links the run as related.

Every start starts an agent: the one `--agent` names, else the best available
profile of the agent tiers, `agents.ranking` or `agents.default`, else one
picked on a terminal. Without any of these, `start` is refused. To work in a
worktree without an agent of its own, add one your space holds with
`shoal worktree add`.

`--agent-tier A,B`, repeated best first, gives the new space its own tiers,
and `--agent-switch any|harness|off` which profiles its agent may switch to
once its own runs out of usage. `--agent-avoid FAMILY`, repeatable, takes that
family's profiles only when no other of their tier is available. A profile's
family is its harness, such as `claude`, unless config sets one. `shoal set`
takes all three, and `set --agent-defaults` drops them. A switched agent
continues on the other profile, and its coordinator hears of the switch.

`--model` and `--effort` override the named profile for one launch. Set
`agents.effort` for all agents that accept it or `agents.profiles.codex.effort`
for Codex. A profile inherits from its `base` before taking shared settings.

The mode decides the kind of space. `--mode` picks the mode, else the mode
whose `label` the issue or PR carries, else `worker`. `worker` works in a
worktree: a branch, PR or copy opens it at the start, and on an issue or a
task its agent starts in the checkout and adds it with `shoal worktree add`.
A mode with `worktree = true` opens it for an issue too. `chat`, `plan` and
`coordinate` have none. Shoal refuses the edit tools of an agent without a
worktree in the repository's checkout. `audit` audits the
code with the focus its task names, such as `--prompt "focus: testing"`, and opens
issues for what it finds. `configure` writes Shoal's config with the user, for
the machine's global config or the repository its task names, as in
`shoal start -m configure --prompt "Configure my-project"`. A mode with
`branch = false` instead starts a workspace at `--base`, else the default
branch's head, without a branch or setup.

`--name` names the new space. Without it, the space takes the title of its
issue or PR, else its branch. `--base` takes a Git ref or a space, by number
or ID. A space, or another workspace's branch, stacks the new workspace on
that branch. `--base` resolves when the worktree is created: a start the queue
holds reads it once it leaves the queue, and waits while the space has no
branch yet. A start without a worktree records `--base`, which
`shoal worktree add` builds on unless it names another.

`--in <workspace>` starts that workspace's own agent instead of a new space.
Give it a task with `--prompt`. Without a prompt or forwarded arguments,
it starts on the workspace's issue. A mode without a worktree,
such as `-m chat`, is refused: start a new space with `--read <workspace>`
instead. A workspace has one agent
of its own, so starting another is refused while one runs, waits in the queue
or is stopped there. `--replace` discards a stopped or asleep agent and starts
the new one in its place.

`shoal contribute` takes the same URLs, for a repository the user does not
maintain. It clones the repository and forks it when the user cannot push
there. It removes the clone once nothing uses it.

### Where a new space goes

`start` creates a child of the space you act in. `--parent` names another
space in your scope as the parent. The user's terminal outside any space acts
in space 0, so its spaces are top-level, and `--parent 0` makes a top-level
space where your scope reaches space 0. The child is in the same repository,
on a new branch from the default branch. A master session creates children in
any registered repository.

Agents start detached from inside a space, and wherever there is no terminal,
such as in a tool call. A start in a mode without a worktree returns once the
space is recorded, with its agent's queue entry; the agent queue opens the
space in a background place. `--here` runs the agent in the calling terminal,
once its workspace is prepared, until the agent exits.

`--fork` starts the child's agent from a fork of your session, so give it only
its task with `--prompt`. With the same model, the child reads your prompt cache
instead of writing the conversation again.

`--machine <number, name or ID>` starts the space on another machine of the
network, below the caller there too. Shoal carries over what the start needs,
such as a forked session and copied files.

### Preparation and the agent queue

`start` returns once the daemon records the new workspace, with the agent's
queue entry. The entry waits while the daemon creates the worktree and runs
setup. Until the worktree exists, commands that read it refuse the workspace.
`--wait` returns once preparation ends.

When preparation fails, the workspace's coordinator hears of it.
`shoal setup <space>` retries it, and `shoal rm <space>` removes the space.
Removing the space during preparation ends it without an alert.
When an agent fails to start, `shoal queue` and `shoal inbox` show its entry
as `failed`, with its error. `shoal resume <space>` queues it again.

The daemon starts queued agents of heavy modes as `max_heavy_agents` allows,
higher priority first. `shoal queue` lists the entries with their `position`
and the `rank` that explains it, and `--now` starts one regardless. It
groups them by state: next, held with what holds it, or blocked. It leaves
out an asleep agent's restore until an update, a message or an answer wakes
the agent. `shoal view <space>/sessions` shows the state of its space's queued
agent.
`shoal set [space] --priority <low|normal|urgent|0-100>` and `start --priority`
set a space's priority, at most your own space's. `--recursive` sets the
priority of the spaces below it too.

`--add-blocker <space|queued agent|issue>`, repeatable, holds the agent, in a
workspace or a space without a worktree, until that work is done: a space or
issue by its selector, such as `s12` or `i42`, a PR or CI run by its selector
or URL, and a queued agent by its entry's ID. A space without a repository
takes an issue's URL. Modes with `implements = true`, by default `worker` and
`coordinate`, assign the issue they start on. Other modes link it as related.
An implementing agent waits at launch and while running when every assigned
issue has an open blocker. Shoal checks forge dependencies and the issue's
"Blocked by" section. A task or prompt leaves blockers unchanged. A new
workspace waits without a worktree, listed as `preparation blocked`. A blocker
only holds the agent: the new branch starts from the default branch, or from
`--base`. `blockers` lists what still blocks the agent.

Use `shoal start --label ios` to label a new space. Use `shoal set s12 --add-label release --remove-label ios` to edit a
space you control. Repeat a flag for more labels. Match the whole string,
including any `=`. Children keep their own labels. `shoal view labels` counts
visible uses. `shoal view s12/labels` shows labels and sources, `m/labels`
groups them by machine and `r:ios/s/labels` shows the spaces in repositories
labelled `ios`. Built-in state labels are read-only. Only the user edits
shared repository labels with `shoal set r12 --add-label ios`.

Use `shoal set [space]` to change the blockers of a space you control, even
before launch. Use the same targets as `start`. Repeat either flag and give
one optional one-line `--reason` for the additions. For example,

```sh
shoal set s119 --remove-blocker i4626 --add-blocker i4630
shoal set s90 --add-blocker s91 --reason "Wait for the new prerequisite"
```

`shoal progress --space s119` shows the targets for removal. Removing an issue
dependency here affects only this space. A replacement holds the launch
throughout. Preparation already running and a working turn can finish.
Removing unfinished work keeps its dependents blocked. Interactive
`shoal rm` offers to release direct waits. Enter and `--yes` keep them.
Use the removed
space's permanent ID from progress, even if another space has its number.
Use `shoal set s123 --remove-blocker <id> --add-blocker s130` to replace it
or omit the addition to release the wait.
Use the same command while a start waits in the hub's pool. Machines check
the new blockers before bidding. A stopped start stays stopped. Use
`shoal resume` to offer it again.

## Child workspaces

```sh
shoal start --branch fix-typo --prompt "…"  # New branch from the default branch
shoal start --issue 42                     # Named after the issue, which it links
shoal start --branch api-part --base <space> --prompt "…"  # Stacked on that space's branch
shoal start --copy --prompt "…"            # A copy of this workspace's files
```

A start inside a space creates a child of the current space, or of the space
`--parent` names. The child has its own worktree, branch, setup and agent, which
receives its issue and PR activity.

A start in a mode with `branch = false` opens a workspace at a commit, with no
branch or PR. Its agent cannot push until `shoal branch create` gives it a
branch. `shoal worktree add --at <ref>` adds a worktree at a commit that your
own space holds.

`--copy` gives the child your committed, uncommitted, untracked and ignored
files. `--checkpoint <number>` gives it one of your checkpoints' files
instead. Cleanup removes a copy nobody changed. `shoal start --copy [--fork]
--prompt "<task>"` starts an agent in such a copy. `shoal start --copy <workspace>`
copies another workspace, live or removed.

`shoal rm <child>` removes a child, including one that a create left
`preparing`.

## Convert a space

```sh
shoal convert worker                    # Your agent goes on in the worker mode
shoal convert plan s12                  # Space 12's, in the plan mode
shoal convert --agent codex -- "<note>" # Codex takes this space's work over
```

`convert [mode] [space]` changes a space's mode, its agent tool, or both. The
space keeps its number, name, parent, children, links, threads, files,
progress and worktree. One without a worktree stays without: the agent of a
space converted to `worker` adds its own. An agent converts its own space and
the spaces below it.

A running agent changes once its turn ends, a stopped or asleep one without
waiting for a turn. The command returns once the conversion is recorded, and
`shoal view` shows it as `converts` until it ends. In the new mode, the agent
goes on from a fork of its session, told the mode's instructions and the text
after `--`.

`--agent <tool>` hands the work to another agent tool, in the space's mode
unless one is given. Shoal attaches the space's sessions to it as `handoff`
files. The new tool starts a new session that is told where they are, then
its mode's instructions and the text after `--`. `--model`, `--effort` and
`--permission` set what the agent runs with.

The mode's permissions apply. A conversion that would raise one above yours
is refused, naming it. The space's coordinator, where it holds them, or the
user can run it.

## Add a worktree

```sh
shoal worktree add fix-login       # A new branch beside the one you work on
shoal worktree add --issue 42      # Take on issue 42, which names the branch
```

`worktree add` adds a worktree on a new branch, from the default branch or
`--base`, from a copy of a workspace's files with `--copy`, or with no
branch at the ref `--at` names. `--adopt PATH` takes over a linked worktree
Shoal does not own in place, from a workspace or the user's terminal. Its setup runs before the command returns,
unless `--skip-setup`. `--path` places it at a new directory, and
`--git-profile` applies a named Git profile. In a worktree, your space
writes and holds the new one while you go on working where you are. In a space
without a worktree, the new worktree becomes yours, and you restart there
after this turn, resuming your session in the mode you have. `--issue` links
and assigns the issue to your space first; without a branch or `--issue`, your
space's linked issue names the branch. A space without a repository of its
own, such as space 0 in the user's terminal or an orchestrator's space, holds
the new worktree, in `--repo` or the current checkout's repository.

## Remove a worktree

```sh
shoal worktree rm        # The worktree containing this directory
shoal worktree rm w12    # Worktree 12
```

`worktree rm` removes a worktree for every space with access to it, once a
checkpoint keeps its HEAD and unsaved files; the branch stays. Each other
space with access is told that its access ended. The agent that works in the
worktree carries on in the repository's checkout once its turn ends, in
`chat` mode; a stopped agent moves there and stays stopped until
`shoal resume`, and its coordinator is told. A worktree another builds on
refuses it. You may remove a worktree you read when you control every space
that holds it. `shoal restore w12` opens it again at that checkpoint and gives
each space left its access back; a space whose agent never ran works there
again, and one whose agent ran moves back, its running agent once its turn
ends. You may restore it when you control one of those spaces.

## Coordinate spaces below

A space's coordinator is the nearest party above it with an agent: the agent
of a space, or else the user, whom space 0, the root of the tree, stands for.
It receives the space's agent's alerts, threads, completion, ready marks, and
the stops and exits that need it, as alerts that name the space; no party
above it does. A stop Shoal undoes on its own, such as an idle stop while the space
waits on a PR, and an exit once the space is done, alert no one. It also receives the
issue and PR activity of a space without an agent of its own. An agent started
with `shoal start` receives its own issue and PR activity, and its coordinator
hears, as one line, only when an assigned PR merges or closes unmerged.

```sh
shoal send <child> "<text>"         # --body-file F, --attach FILE, --wake
shoal send s.//s "<text>" --yes     # Each space below yours
shoal send <thread> "<answer>"      # In a thread it holds you in
shoal stop <child>                  # --skip-children stops only the child
shoal interrupt <child>             # Cancel its agent's turn, keeping it running
shoal restart <child>               # Its agent
shoal resume <child>                # Bring back its agent
shoal restore --discard-agent <child>  # Discard its stopped agent instead
shoal files <child>
shoal absorb <child> [--into <space>] [--force]
```

These commands act on a space's agent:

- `stop` stops the child's agent and the agents below it, keeping their
  sessions. It cancels agents queued to start there.
- `interrupt` cancels the agent's current turn. The agent keeps
  running.
- `restart` stops the agent and starts its session again at once.
  `--wait` restarts it once its turn ends, and `restart --cancel` drops that.
- `resume` continues a turn that an interrupt ended. It queues stopped agents,
  whoever stopped them, and launches that failed. It refuses a workspace whose
  setup failed and names `shoal setup`, which retries setup first, and one
  whose preparation waits, naming what it waits for.
- `restore --discard-agent` discards a stopped agent with its last sessions,
  stopped commands and failed launch. The files stay.

`--all` acts on every space your scope reaches on this machine but your own,
and `--machine <number>` on those of another joined machine. `stop --yes`
confirms that an execution Shoal cannot prove ended did end. A space outside your scope is
refused.

`absorb` moves a done child's work into your space, or into the space in your
scope that `--into` names, then removes the child:

- Your space gets its access to worktrees, with its holds. Where both have
  access to one, you keep the wider access, and hold it when either did.
- Its links, attached files, open threads and children move over. Its
  children move up one level.

It merges no code and changes no branch or file. To combine its branch with
yours, run `shoal merge <its worktree> --into <your worktree>`, before or
after. `absorb` refuses a child that is not done, and changes nothing.
`--force` stops the child's agent and absorbs it as it is.

### Decide the requests of spaces below

A child's approval request goes to its coordinator first.
`shoal approvals --approve <request>` approves a request that a
[permission](#permitted-actions) governs, such as a proposal, a push or a
merge, only where your own value for that permission is `direct`. `--title` and
`--body` edit a proposal first. It approves any other request only where you
hold an approved grant for it, or your `decide` permission is `direct`.

`--deny <request>` denies a request, with `--reason`. For an issue proposal,
`--duplicate-of` or `--duplicate-of-approval` denies it as a duplicate.
`--escalate <request>` passes a request to the next party above that may decide
it.

## Inspect one machine

Use `--machine m2` with `shoal queue`, `shoal leases`, `shoal log` or
`shoal alert list` to inspect one machine from any space. Give no space
target. Leases cover all workspaces you control on m2. The log includes
daemon events. The alert list shows the user's alerts recorded on m2,
including saved copies while m2 is offline. Both the machine log and the
user's alerts require `notifications`.

## Follow progress

```sh
shoal list            # Spaces, children below their parent; --no-worktree, --hidden
shoal inbox           # Threads, approvals, waiting or failed spaces, ready marks
shoal status s3       # Its status line: state, mode, machine, PRs, blockers
shoal view s3         # Its overview: path, branch, setup, base, relations, sections
shoal view s3/cleanup # One section; also session, usage, lease, permission, diff
shoal log 3           # Its log; --all for every event, --follow
shoal alert list      # Your alerts; --unread, --space S, --all
```

`status` prints a space's one line, and `view` the rest:

- the overview lists a workspace's path, branch, base, readers, setup, CI job
  and last sync, and any space's parent and the worktrees it reads;
- `status s3/pr` and `status s3/i` give the state of its PRs and issues, and
  `view pr12` their checks and reviews;
- `/sessions` names its agent, mode, turn, sleep, restart, queued launch and
  retries, with its terminal sessions and transcripts;
- `/usage` lists its executions, leftover processes, latest turn and CI jobs;
- `/leases` its leases and requests for them, each after its path. `/ports`,
  `/sims`, `/containers`, `/resources`, `/repos` and `/secrets` show one kind,
  `/ports/web` one port, `/resources/devices/tests` one lease of a pool and
  `/ports/web/number` one value. Without a space, as in
  `shoal view ports/web`, it is your own space's; `m/ports` is a machine's;
- `/catalog` what its configuration lets it acquire and how much of each pool
  is available, `/catalog/ports` one kind and `/catalog/resources/devices` one
  pool. `/history/sims` its requests for clean simulators;
- `/cleanup` why cleanup keeps it, its completion and the PR watch that keeps
  it, in `pr_watch`;
- `/permissions`, `/diff`, `/conflicts`, `/progress` and `/files` the rest.

`list --json` gives each space's record. `list` and status lines show the
`agent_state` that agents' hooks report: `working`, `waiting` or `idle`. `list` leaves out hidden spaces, such as a
waiting seed build's task space, which `--hidden` adds. `list --machine <m>`
lists only one machine's spaces, and without a value this machine's. Outside
a space, `status` shows the daemon.

`log` lists what happened to a space, oldest first, such as its agent starts
and exits, links, PR changes, threads, approvals, completion and removal.
When a removal failed or stopped, the log says where. Select a removed space
by its ID. Outside a space, `log` lists every space's entries with the
daemon's.

`list` shows every space you read, your own subtree first, and `--json`
marks each with `controls`. Pickers offer the spaces a command may act on.
`inbox` shows what waits in the spaces you control.

On a machine joined to a hub, `list`, `inbox` and status lines also show other
machines' spaces, each with its `machine`. Commands reach those
spaces through the hub, except those that need the machine they run on, such
as leases, which name that machine. While it is offline, an alert, answer,
approval decision or stop waits until it connects, and other commands fail.

The user's alerts report agent stops and exits that need them, thread posts,
busy resources, pending approvals and cleanup Shoal did on its own. Reading them marks them read.
Scoped callers read them as their `notifications` permission allows.

## Place in the tree

```sh
shoal reparent 7 3    # Space 7 and the spaces below it go below space 3
shoal reparent 7 0    # Space 7 becomes top-level
```

`shoal reparent` moves a space below another one that could take it as a new
child, or to the top level. Only its parent changes. Its agent and the
coordinators it leaves and gains get an alert. A removal or move of either parent or the space refuses it. Removing a
space removes the spaces below it, so move a child away first to keep it. You
move only the spaces below your own, into a parent your scope reaches.

## Edit a space

`shoal set --name "<name>"` names the space's work, in free text at most 40
columns wide. Lists, and the tabs and windows Shoal opens for the space, show
the name. The branch and the worktree directory keep their own names.

`shoal set s119 --name "Fix admission" --priority urgent` changes both
together. Only priority reaches children with `--recursive`.
`shoal set s119 --request-name` asks the running agent to choose a name.

## Progress

```sh
shoal progress "Reproduced; the cause is the query limit"  # "" clears it
shoal progress [--space S]          # Show the status line and steps
shoal progress --steps < plan.md    # `- [ ] name` / `- [x] name` per line
shoal progress --add-blocker i1468 --reason "CI runner is down" [--step 3]
shoal progress --remove-blocker 1468 [--step 3] [--space S]
```

`progress` sets the space's status line: one line, in the agent's words, that
`list` and `view <space>/progress` show. Claude Code's and Codex's plan tools set the steps
through Shoal's hooks; other agents use `--steps`. With `[pr] progress` on,
each open draft PR the space opened or was assigned ends its body with the
status line and steps, until it leaves draft. Progress changes notify nobody;
a coordinator reads its children's progress when it needs it.

`--add-blocker` records what blocks the space, or with `--step` one step, as
`shoal progress` numbers them. A blocker is an issue, PR or CI run by its
selector or URL, or a space by its selector or ID. Give it a one-line `--reason`. A step's
blocker moves with a step the plan renames in place, and goes away with the
step when the plan drops it; Shoal tells you of each, with the command that
undoes it.

A space is blocked while it has a blocker of its own, or while every step not
done has one. Lists show it as `blocked`, and its coordinator hears of it
once. Once a blocked agent's turn ends, Shoal stops it, first waiting for
the user while they are engaged with it, such as after they woke it. Shoal
restores it once nothing blocks the space, and its first message names what
cleared. An alert that wakes it, such as a thread post, a `--wake` alert or a ready
mark, completion or blocked notice of a space below, restores it for one turn
while the space is still blocked, and says what still blocks it. Activity on
its own issues and PRs waits for the next restore. A blocker clears when its
issue closes, its PR merges or closes, its space is done, or its CI
run passes. A CI run also clears when a later run of its workflow passes on
the default branch.

A space's blockers stay in Shoal and write nothing to its issues. To record
on the forge that one issue waits for another, use
`shoal issue edit --add-blocker`.

A coordinator removes a blocker of a space below with `--space`.
`shoal resume` restores a blocked agent at once. `shoal done` removes the
blockers.

## Sleep

```sh
shoal sleep                 # Asleep from the end of your turn until the next
shoal sleep --after-each-turn  # Back to sleep after every turn until --undo
shoal sleep s12 --manual      # Queue updates until explicit undo
shoal sleep s12 --manual --interrupt  # Also interrupt the current turn
shoal sleep --for 20m -- "Check whether CI finished"   # Or --until 14:30
shoal sleep --undo [space]  # End sleep and cancel any outstanding timer
```

Manual sleep queues messages, updates and fired timers immediately, even
while your turn finishes. Only `shoal sleep --undo` releases them. You can
undo sleep even when the user or your coordinator set it. Passive updates
alone wait for your next turn.

A mode can set `idle_wake_minutes`, which is 60 for `worker`. Its agent then
receives a message once it has stayed idle that long, and again after each
further period, until its space is done: "You have been idle for 60 minutes.
Continue your work if any remains; otherwise run `shoal sleep`." An agent with
nothing to do until something arrives runs `shoal sleep`. From the end of its
turn, it gets no idle wakes.

Shoal stops an idle agent that is not light seconds after its turn ends, and
keeps its session. When the user is engaged with the agent, Shoal waits
instead twice as long as the user usually takes to come back to it. It keeps
the agent running while the space's `shoal run` command or its PR's CI run is
predicted to end within 5 minutes, unless the agent ran `shoal sleep` or other
work needs its memory. The agent takes no queue slot until an update, a message,
an answer or the user wakes it.

`--for` or `--until` sets the space's timer, replacing any earlier one. When
it is due, the agent receives the text after `--` as a message, or a note that
the timer fired. Manual sleep holds that message too. The timer survives restores and daemon
restarts until `--undo` or `shoal done` cancels it. A loop sets its next timer
each turn. Shoal refuses Claude Code's own timer tools, since Shoal's stops
end their timers.

A coordinator puts a space below to sleep with `shoal sleep <space>`. `list`
and `view <space>/sessions` show an agent that Shoal stopped on its own as asleep, with why
and what wakes it. An agent that `shoal stop` stopped, or that quit, stays
stopped until `shoal resume`.

## Issues and pull requests

```sh
shoal pr open [--title T] [--body-file F] [--label L] [--draft]
shoal pr edit --title T --add-label L --no-draft
shoal send pr<N> --body-file F [--attach FILE]  # Comment on the PR; i<N> for an issue
shoal send pr<N>/post<M> --body-file F  # Reply in that review comment's thread
shoal amend pr<N>/post<M> --body-file F [--attach FILE]  # Replace a comment you wrote
shoal resolve pr<N>/post<M>             # The review thread of that comment; --undo reopens it
shoal react pr<N>/post<M> +1 [--remove]  # React to a comment; pr<N> for the PR itself
shoal pr review [<number>] --comment --body-file F --line PATH:LINE 'text'
shoal issue open --title T --body-file F [--link] [--repo OWNER/NAME] [--blocker ITEM]
shoal issue edit [N] --add-blocker ITEM --remove-blocker ITEM
shoal issue ls <words> [--match keyword|meaning|both] [--state all] [--label L] [--author A] [--limit N]
shoal label ls [--repo R]
shoal label create NAME [--color d73a4a] [--description D] [--exclusive]
shoal label edit NAME [--name NEW] [--color C] [--description D] [--no-exclusive]
shoal label rm NAME --yes
```

These commands act on the linked item, or on the number or URL given. Shoal
acts as the agent account and records each change it makes. `issue` has the
same `edit` and `close` commands as `pr`.

`pr open` pushes the branch, then links the branch's open PR or opens one. The
first assigned issue gives the default title. Without a body, the PR gets a
`Closes #<number>` line for each assigned issue; a given body is used as it
is. Opening refuses an item that lacks a label `required_labels` asks for.
`pr open`, `issue open` and `ready` report `warnings` for missing labels or
template headings. `label ls` lists the labels issues and PRs can take, with
their meanings, and marks those inherited from an organization or group.

`label create` and `label edit` change the repository's own labels, as the
`labels` [permission](#permitted-actions) allows: `direct` changes the label,
and `propose`, most modes' value, exits 0 with `proposed`. The approver may
adjust the name, color and description, and approval makes the change and
tells you the result. `edit` keeps what its options leave out, renames with
`--name`, and clears the description with `--description ""`.

`label rm` takes the label off every issue and PR, closed ones too. It
counts the open issues and PRs, drafts included, that carry the label. Under
`direct` it needs `--yes` and then deletes the label. Under `propose` it
proposes the deletion with those counts, and approval deletes the label. If
the label or either count changes before the delete, Shoal deletes nothing.
Run the command again for a fresh plan.

`pr edit` also takes `--body-file`, `--add-reviewer`, `--add-assignee`,
`--milestone` and `--draft`; `shoal pr reviewers` lists who can review.
`shoal amend pr<N>/post<M> "<text>"` replaces a comment the agent wrote,
and `pr close` closes the PR. `open`, `edit`, `amend` and `send` take
`--attach FILE`.
The body shows an image or video where it references the file as
`![alt](FILE)`, and links any other file there.

`shoal diff pr12`, `r2/pr12`, a PR's URL, or `pr` for the linked PR prints the
PR's diff as its forge serves it, which `git apply` accepts, in any space.

`shoal view` numbers each comment as a post. `shoal send pr<N>/post<M>`
replies in the thread of a review comment's post, and
`shoal resolve pr<N>/post<M>` resolves that thread. A lone selector with
`--attach` sends only the files there.
`view --json` lists reactions.

`pr review` comments on lines of the diff. Pass `--line`, repeated, or
`--old-line` for a removed line. Or pass `--comments-file F` with a JSON array
of `{"path", "line", "body"}` objects, adding `"side": "old"` for a removed
line. A comment on a line the diff does not show refuses the whole review,
before anything is posted.

`issue open` records the issue as opened by the space; `--link` assigns it
instead. While an agent works an assigned issue, Shoal adds the agent account
to the issue's assignees on the forge, and removes it when the work stops.

`issue edit --add-blocker ITEM`, repeatable, records that an issue or PR, by
selector or URL, blocks the issue: as a dependency on the forge, or where the
forge records none, as a line of the issue's "Blocked by" section. Keep that
section when you edit the issue's body. `--remove-blocker ITEM` removes the dependency or line, whoever wrote it, and
`issue open --blocker ITEM` records one on the new issue. If the issue needs
approval, Shoal keeps the blockers and reports their outcomes in the
decision message. An issue blocker stays until removed. A space's own blocker, which
`shoal progress --add-blocker` records, stops its running agent and goes with
the space. `--json` gives each blocker's `outcome`: `dependency`, `existing`,
`line` or `removed`.

`--repo OWNER/NAME`, or a repository URL on another forge, opens the issue in
another repository, as the `issue_other_repositories` permission allows. The
other issue and PR commands take `--repo`, or an item's URL, for any
repository, registered or not. An agent reads other repositories' items;
changing them is the user's job.

`issue ls` and `pr ls` match their words both by keyword and by meaning by
default, or by keyword alone on a forge that cannot search by meaning.
`--match` picks one way.

`shoal pr revert [<number>]` opens a PR that undoes a merged one. Where the
forge cannot, Shoal opens it from a child workspace already marked done,
which goes once the revert merges.

Some of these commands follow a [permitted action](#permitted-actions):

- `pr review --approve` and `--request-changes` follow `pr_review`. They act
  as the host's `review_token`, which must be set and must not be the account
  that opened the PR.
- `merge` of a PR, with `--auto` and `--cancel-auto`, follows `merge`. An
  approval binds the PR's head commit, the merge method and a squash's
  message.
- `ci approve` follows `ci_approve`.

### The forge

`shoal forge capabilities` lists what the forge supports, such as resolving
threads, rerunning jobs or reading job logs, and what to do instead.

`shoal forge api 'repos/{owner}/{repo}/<path>'` sends a GET to the forge's API
and prints the JSON; `--repo OWNER/NAME` names another repository. Other
methods go only to the space's own repository, as its `api_writes` permission
allows. `direct` sends them, `propose` asks for an approval bound to the
method, path and body, and `deny` refuses them.

Read a CI run with `shoal view ci2765` or its URL, and list runs with `shoal ci ls`,
rather than through `shoal forge api`. On Forgejo, the number in a run's URL
is not the ID that the API's `actions/runs/{id}` takes, so that path with the
URL's number reads another run.

`shoal forge download <url> --output <file>` saves an image or attached file
from the forge, with the same login.

## Permissions

A space's permissions come from its agent's mode in config. Each is no wider
than the same permission of the space above. Each key that a `--permission`
given to the agent sets then takes that value. `shoal view <space>/permissions`
lists the space's permissions, each with where it comes from. A command that acts on a
space below uses your own permissions.

`shoal start --permission KEY=VALUE`, repeatable, gives a child a permission
whatever its mode allows, such as `--permission push=propose`. You give only
values your own space holds; a wider value is refused. `shoal resume` and
`shoal restart` take `--permission` too. It sets the keys it names and keeps
the rest, and `KEY=mode` returns a key to its mode's value. Without
`--permission`, they keep every key.

### Proposals and pushes

When the space's permissions require approval for issues and PRs,
`issue open` and `pr open` exit 0 with `proposed`, an approval request,
instead of the item. `pr open` still pushes, unless pushes need approval too.

The user approves a proposal, or a space above whose own permission opens the
item directly. Either may edit its title and description first. The decision
arrives as a message. It names the opened item, or for a denial the reason or
the duplicate issue. A proposed issue stays after the space is removed. A
pending PR proposal keeps the workspace from cleanup. A new commit outdates it
until `pr open` runs again. A space without a worktree proposes issues, never
PRs.

When the `push` permission requires approval, `pr open` pushes nothing. It
proposes the PR together with the push, or only the push for an open PR. Plain
`git push` reports the push as rejected and `waits for approval <request>`;
`--force-with-lease` works the same way. On approval, Shoal pushes the
approved commit and opens the PR that waited for it. A new commit outdates the
request until the next push or `pr open`. A pending push keeps the workspace.
With `push = "deny"`, `pr open` and `git push` fail with the reason.

### The gate

Under a permission of `gate`, an agent called the gate decides the request at
once, instead of the user. An allowed request goes ahead as an approved one
does. A denial arrives as a message with the reason. Running the command again
asks again, until three denials of the same action refuse it. A request the
gate passes on goes to the party above that may decide it.

### Permitted actions

Other keys govern administering Shoal and actions that reach beyond a space.
`shoal config reference` says what each key governs and its default. These
are the ones agents meet most:

- `admin`: administering Shoal, such as `config set`, `repo add`, `cleanup`
  other than `cleanup outputs`, `setup --skip`, `contribute` and restoring
  removed workspaces. You set a permission in config only to a value your
  space holds.
- `skip_queue`: starting agents, commands and jobs ahead of the queue, with
  `--now`, `--focus` or `queue start`.
- `daemon`: the daemon's service commands and `shoal update`.
- `notifications` and `decide`, each `deny` or `direct`: reading the user's
  alerts, and deciding the requests of the spaces below as the user does.
- `read_store`: reading and copying the store with `shoal daemon dump`.

With `propose`, the command exits 2 with `approval_pending` and the request.
The request goes to the space above whose own value is `direct`, or to the
user. Once it is approved, the same command proceeds once. The `orchestrate`
mode holds every key at `direct`, except `daemon`, `triggers`, `skills` and
`api_writes`, which it proposes. Other modes propose `admin`, `skip_queue`,
`ci_approve`, `pr_review`, `triggers`, `skills` and `labels`, and are denied
the rest.

### Approval requests

```sh
shoal approvals
shoal approvals --approve <request>
shoal approvals --deny <request>
shoal approvals withdraw <request>
```

A command that needs approval returns `approval_pending` with the request
number, and `approval_denied` once it is denied. Run it again after approval
to proceed. `--reason` states the purpose of protected access. A request goes
to the nearest party above with an agent that holds its permission at
`direct`, or for a request no permission governs, to the nearest party above
with an agent. The user, at space 0, holds every permission at `direct`.
Unscoped callers decide any request. Approving a resource reserves no capacity.

## Links and watches

```sh
shoal link pr12 assigned               # Or i42, ci2765, r12/pr7 or a URL
shoal link pr23 related
shoal link <run-url> related
shoal unlink [pr | pr12] assigned
shoal view [pr12 | <url>] [--no-comments] [--check '<name>']
shoal watch pr [--timeout <seconds>]
```

A link names its relation last:

- `assigned`: the space's own work.
- `opened`: an item the space created another way.
- `related`: an item the work relates to.

Each item has one relation. Assigning an item replaces its opened or related
link. An assigned item refuses another relation until it is unlinked.
`unlink` with a kind's prefix alone, such as `pr`, unlinks every item of the
kind under the relation.

A space can have several assigned issues. The first names a new branch and
gives a new PR its title. Commands that act on the assigned issue need its
number once there are several.

Assigning an issue that another space works, one that links it as assigned
and is not done, is refused, naming that space. Spaces above and below yours
never count. `link`, `start` and `worktree add` take `--yes`
to assign it anyway, which tells both spaces and their coordinators.

A workspace can have several assigned PRs, whatever their head branch, such
as a stacked PR pushed from the worktree. After `done`, cleanup waits until
all of them have merged and contain HEAD, or the default branch has their
changes. A PR closed without merging keeps it waiting until it is unlinked.

`shoal view` shows every linked item with its relation, description,
comments and reviews, inline comments included. A PR also lists its commits
oldest first, even with `--no-comments`. For failed CI jobs, it shows
their URLs and, where the forge reads job logs, their log tails. `--check`
selects one check's log.

### Activity of watched items

A space follows its starting issue, assigned issues, assigned and related PRs
and linked runs. Both `shoal watch` and `shoal watch pr` include related PRs.
Link a PR as `related` for updates without taking responsibility for its
completion, CI or review status. Only an assigned PR supplies the default for
`view --check`. Unlinking ends the watch.

Shoal logs and delivers comments and reviews, edits, changes to issue
dependencies, CI results, merge conflicts, closing, reopening, merging
and lookup failures. Shoal keeps reporting activity on a merged
PR until the space is done. A failed check comes with its failing step,
its failed tests and whether its runner stopped mid-step, and passed
checks once none on the PR's head is pending. A dependency names
the item that blocks the issue. Edit the issue to change its dependencies.
Shoal leaves out what the space itself did through Shoal, and the assignees
it adds or removes on its own. A workspace gets people's forge reviews of its
PR as written reviews, and replies in their threads as posts there, rather
than as PR activity. Watches treat earlier comments and edits as
seen when a space links an item or an agent starts a new session.

After the agent starts, each new assignment delivers the whole issue or PR
once as an `assigned` update, just as in the first message. The agent needs
no `shoal view` unless the update says what it left out. This includes an
existing PR that `pr open` finds. Shoal skips the update for items the same
command creates, repeated assignments and `opened` or `related` links.

Where `[pr] watch_merge_runs` is on, the space's own merge into the default
branch also links that commit's CI runs on the default branch as related. Its
own merge is the merge of a PR linked as assigned or opened, or a local
`shoal merge` that pushes its branch. Shoal reports
their ends, and they keep the space until they finish.

Hooks deliver activity to Claude Code, and to a workspace's Codex in a place
its host types into, when Shoal launched them. The activity arrives as context
after tool calls, and starts the next turn after a turn ends. An ACP agent's
wrapper sends it as a message: at once while the agent is idle, and after its
turn ends while it works. A delivery replaces a running watch.

Other agents run `shoal watch pr`, which returns `updates`. Without
`--timeout` (1–3600 seconds) the wait has no limit. `timed_out` with empty
`updates` means no update. A newer wait supersedes a running one, which
returns `superseded: true`. A wait for an item the space does not follow
includes the item's existing activity, and waits share a cursor per
space. A `lookup_failed` entry names a lookup that
failed. A `base_merged` update means the base workspace merged. It says
whether Shoal retargeted the PR and gives the rebase command.

### Saved watches

```sh
shoal watch pr42 --save                # Or a set, such as s21/pr or s:blocked
shoal watch s12/progress,blockers --save
shoal watch m:offline --save --on added   # added, removed, changed; all by default
shoal view watches
shoal unwatch pr42
```

`watch --save` saves a watch of each path and returns. Shoal then alerts your
space when an entity comes to the path, leaves it or changes, whether or not
your agent runs. Use it to hear of something you neither link nor want to
wait for. A set is read anew each time, so it may be empty now. Everything
that changed since you read the last such alert arrives in one.
`--space` saves a watch for a space below you. A watch reports only what its
space may read, and gives no control of it.

`shoal done` suspends the watches, and `done --undo` resumes them with one
alert of what you missed. A later release saves without `--save`.

## CI

```sh
shoal ci ls [--pr N]
shoal view ci2765 [--job '<name or ID>']   # Or the run's URL
shoal ci rerun [--check '<name>'] [--pr N]
shoal ci rerun <run-url> [--failed]
shoal ci cancel [--check '<name>' | <run-url>]
shoal ci run <workflow> [--input NAME=VALUE] [--branch B]
```

`view ci2765` lists a run's jobs with the log tails of the failed ones. `--job`
prints one job's whole log, by its name or listed ID, whatever its result.

`ci rerun --check` reruns a failed check on the linked PR's current head.
Without `--check`, it reruns every failed check. `ci cancel` cancels running
and waiting checks. With a run URL, both act on that one run.

`ci run` starts a workflow, by its file name or its link. It runs on the
space's branch, on the default branch for a space without a worktree, or on
`--branch`. This is a new run, not a rerun: on Forgejo, a failed check on the
PR stays failed. When `ci run` links the run as opened, a watch reports when
it finishes.

A space's agent acts on the runs of the default branch, of the branches of the
workspaces below it, and of their PRs on any commit. `--repo`, or a run's URL,
names another repository; anyone reads its runs, and only the user links and
acts on them.

A PR from a fork or a first-time contributor can show runs that wait for
approval instead of checks. `shoal view` lists them in `waiting_runs`.

## Local reviews

```sh
shoal review request                # Or a space's number or ID, a PR URL, --pr N; --agent A
shoal review ls                     # Reviews, newest first, with unresolved findings
shoal view review                   # The latest; s3/review2 or review2 for one
shoal watch s3/review2
shoal review cancel [<review>]
shoal review publish [<review>]     # Post a finished review on its PR
shoal thread switch s3/t1           # Your edits from now on fix finding s3/t1
shoal send s3/t6 "Only on empty input?"  # The reviewer answers in the thread
shoal resolve s3/t1 fixed
shoal resolve s3/t2 false-positive --reason "The caller checks the length"
shoal resolve s3/t3 wont-fix --reason "..."
shoal resolve s3/t4 deferred --issue 1240
shoal resolve s3/t5 duplicate --of s3/t2
```

`review request` asks a reviewer for a review of the committed HEAD.
Uncommitted edits stay out of it. With a PR URL, or from a space without a
worktree for its linked PR, it reviews the PR's head. The reviewer is an agent
in the `review` mode, in a workspace of its own at the reviewed commit, below
the workspace whose work it reviews, or at the top for a PR no workspace owns.
A request wakes the newest reviewer the target has, its workspace moved to the
new head, or starts one, of another agent family than the author's where one
is available; `--agent` with another agent starts a second one. It shows in
`shoal queue` as any agent, and sleeps between rounds.
`shoal start --mode review` always starts a new reviewer.

The reviewer writes its review with `thread open`, `send` and
`review submit`. Each finding is a `review` [thread](#threads), held by the
workspace and numbered in its space. Its opening post points at the reviewed
lines. Once the review is submitted, its summary and all its threads reach
the workspace's agent in one message, and its coordinator as one line.

The holder resolves a finding's thread with `resolve` and an outcome,
or posts in it with `send`, which wakes the reviewer to answer there. A
blocker resolved as `false-positive`, `wont-fix`, `deferred` or
`withdrawn` stays open
until the reviewer or the user agrees: the resolve posts Agree and Disagree
choices, answered with `send <thread> --action agree|disagree`. Disagreeing
keeps the finding open. The next
review checks each `fixed` finding against the edits made for its thread.
When the problem remains, it reopens the thread with a post saying why.

A repository can require a review. Then `pr open` of a new PR, `ready` and
`merge`, of a PR or a branch, are refused until a finished review covers the
commit they act on. Every thread that review opened or reopened must also be
resolved. A review whose reviewer an agent influenced, by a message, a thread
outside its findings, a start with a task, a conversion or a permission
change, covers nothing, and a request starts a new reviewer instead. A
refusal starts no review; it names `shoal review request`.

`review publish` posts a finished review on its PR as a comment review of
the commit it covers, or a series' reviews each of its own commit. A
finding on a line the PR's changes show becomes a line comment, whose
forge thread then syncs with the finding unless `--no-sync`: a reply on
the forge lands in the finding, a post in the finding replies there, and a
resolve on the forge by anyone but the agent account settles the finding
as `dismissed`. A review a trigger started publishes itself. A review
someone else submits on the forge arrives as a review by `<login> on the
forge`, whose line comments are threads that sync the same way; an
approval there counts for the gates only from the user.

### Your own review of a space below

```sh
shoal thread open "Retries are unbounded" --space <space> --code src/fetch.rs:40-52 \
  --severity should-fix --body "Cap them at the configured limit."
shoal review submit [--approve] [--body T | --body-file F] [-s space]
shoal review cancel [<review>]      # Drop a pending review with its comments
```

You, or the user, review a workspace's work as the reviewer does. A thread
you open towards a workspace below you with `--severity` starts your pending
review of it. While it is pending, a thread you open towards that workspace
without `--kind` is a comment of that review. A comment is a `review` thread
that only your side and the user read, and its posts reach nobody yet. An
explicit `--kind` opens a thread outside the review. `--severity
blocker|should-fix|nit` says how much a comment matters, which the review's
tallies count.

`review submit` records the workspace's HEAD. It delivers the summary and
every comment to the workspace's agent in one message. A comment's opener
resolves it, and the holder's posts reach the opener. The review gates count a
submitted review once every comment is resolved. They count one without
comments only with `--approve`.

## Ready marks

A ready mark says that a space's agent needs the user before it can go on.
Its work is ready for review, or it has a decision or a question for them.

`shoal ready` marks the linked items, or the space when nothing is linked,
for the user's integrations. It takes a linked draft PR out of draft, unless
`[pr] undraft_on_ready = false`. It skips a linked PR that is not open, or
whose head on the forge is not HEAD, and names each on stderr with its reason.
New commits leave a mark as it was. `shoal ready --undo` withdraws the marks,
and `--draft` also returns the PR to draft.

## Alerts

```sh
shoal send "<text>" [--attach FILE]   # Up: to your coordinator
shoal send "<text>" --wake            # Starts the recipient's next turn
shoal send <child> "<text>"           # Down: to the agent of a space below
shoal send s3/s:-done "<text>" --yes  # Down: to each member of a set
shoal send [S] --in-chat [--attach FILE]  # Your turn's final message
shoal alert list [--unread]           # Your space's alerts
shoal alert withdraw a7               # Take back one you sent from whoever has not read it
```

An alert is a one-way notice. It tells someone something without asking, and
affects neither completion nor cleanup.

An alert you send arrives with the recipient's next activity. `--wake` starts
an idle recipient's next turn instead: send it when the recipient must act
now, such as to stop a server that holds your port. A Claude Code, Codex or
ACP agent that has taken no turn, queued to launch or idle at the empty prompt
it started at, takes your alert as its first prompt, with or without `--wake`.
A stopped agent that `shoal resume` restores starts its turn with the alerts
you sent it since it stopped.
`shoal send` says for each space whether the alert wakes its agent, and
`--json` marks those with `wakes: true`. Shoal's own alerts wake or wait by
their kind: answers, decisions, reviews and failures wake, and notices such as
machine load wait. A post in a thread always wakes.

Without a space first, `shoal send` goes up to your coordinator, as one line.
A space's selector first sends it down to that space's agent, and a set of
spaces, such as `s.//s` or `r12/s`, to each member's in your scope after
listing them, which needs `--yes` without a terminal. A member that refuses it
is listed as refused. `shoal send` prints the alert's number, one for a whole
set. Its sender withdraws it by that number from each recipient that has not
read it, on every machine. `shoal alert withdraw --space` withdraws it from one
space, which may be on another machine.

The user, Shoal and your coordinator send your space alerts, such as a request
to free memory or disk space. Hooks deliver them with PR activity. A new alert
that wakes also ends `shoal watch pr` with an `alerts` array, which carries
any that wait too, and `shoal alert list` shows them. Each alert is shown once, with an `Attached file:` line for each
file attached to it.

An alert's or a post's text names an entity with its selector in double
brackets, such as `[[t5]]`, `[[pr42]]`, `[[s3/s]]` or `[[.]]`. Shoal resolves
each reference in your space when you send it, and refuses the text when one
names no entity. Each reader sees it in its own numbering, with the entity's
name and state, such as `pr42 (Fix login, open)`. Bare text, selectors in
Markdown code and an escaped `\[[pr42]]` stay text.

`--in-chat` sends your turn's final message as the alert once the turn ends,
for an agent with Shoal's hooks. It names whom the alert goes to, and
`shoal log` shows the alert's number once it is sent. A prompt the user
submits during the turn drops the alert. Shoal tells you when your final
message goes unsent.

## Threads

```sh
shoal thread open "<name>" [--space <space>] [--kind question|request] [--code PATH[:FIRST-LAST]] \
  [--body T | --body-file F] [--severity blocker|should-fix|nit]
shoal send <thread> "<text>" [--choice A --choice B --recommend A --reason R | --ui FILE] \
  [--attach FILE] [--code PATH[:FIRST-LAST]] [--edits 12,14] [--body-file F] [--wait]
shoal send <thread> --action <ID> [--value KEY=VALUE]  # Answer the other side's surface
shoal send <thread> --in-chat        # Your turn's final message is the post
shoal amend <thread>/post<N> "<text>"  # Replace a post you wrote; --body-file F
shoal react <thread>/post<N> +1 [--remove]  # Or -1, laugh, hooray, confused, heart, rocket, eyes
shoal thread forward <thread> [--space <space>] [--note "<text>"] [--unlink]
shoal thread invite <thread> <space>... [--note "<text>"]  # 0 for the user
shoal resolve <thread> answered   # A request: done; any: duplicate --of, withdrawn --reason
shoal resolve <thread> --undo
shoal thread list [--space <space>] [--state open|resolved|all]
shoal view <thread>
shoal link s3/t2 related
shoal unlink s3/t2
```

A thread is a conversation between its opener and its holder, the side asked
now. Both sides post in it. A `question` asks for an answer. A `request` asks
the holder to do something, such as implement the code it points at.

`thread open` opens a thread with your coordinator. Ask there rather than in
a dialog of your agent tool, which nobody but your terminal sees: Shoal
refuses Claude Code's `AskUserQuestion`. With
`--space`, it opens one with a space below you. From the user's terminal, it
opens one with a space. With `--body` or `--code`, it posts at once: the
opening post is the body, else the thread's name, with the references.
Nobody hears of an empty thread.

Each post reaches the other side as an alert, which wakes an idle agent, and
reaches the user as one line. Each space taking part numbers the thread in
its own sequence, so `s3/t2` and `s12/t5` may name one thread, and output
prints your space's number. Inside a space, `t2`, or a bare `2` where only a
thread fits, names a thread of your space; give others with their space.

You post on the side you took part on, such as the opener's or an earlier
holder's, and your post reaches that side's current party too. A space above
one that took part posts as a participant. A participant's post reaches
both sides and takes no turn. A participant neither offers nor answers a
surface, and hears the replies from then on.

A post states its text, in Markdown. It may offer a surface, an interface the
other side picks or fills in. `--choice`, repeated, offers one button per
choice, numbered from 1, with the one it recommends and why. `--ui FILE` offers
any A2UI 1.0 `createSurface` message of the basic catalog's components; its
images name files sent with `--attach`. A post shows its surface as text. The
text ends with one line per action: its id, label, the `--value` keys it takes
and the command that answers it. `--action ID` answers the other side's latest
surface with that action, and `--value KEY=VALUE` gives each value it takes.
Shoal never reads text as an action. `--wait` waits, without a time limit,
for the next post from another side and prints it. `--in-chat` makes your
turn's final message the post, for an agent with Shoal's hooks. When the user
submits a prompt in your chat, that prompt answers it. A turn has one such
mark, for a post or an alert; another `--in-chat` replaces it and names the
one it replaced.

`--code`, repeatable, points a post at a file, or some of its lines. The file
is in the worktree of a space in your scope, or of one your space reads. `--attach` sends a copy instead. The other side receives each
reference with the lines' snippet. Shoal follows the code as it changes:
`view <thread>` shows each reference where its lines are now, or marks it
`changed` or `outdated`.

The opener or the holder forwards its role in a thread, down to a space it
reaches, or up to its coordinator, never to the other side. The
new party reads what came before and receives the posts from then on. You
receive them too, unless `--unlink`.

`thread invite` brings spaces you read, or the user as `0`, into a thread as
participants. Each is woken with `--note`, such as the plan to agree on, and
hears the thread's posts from then on.

The opener resolves its thread:

- `answered` for a question;
- `done` for a request, once it accepts the work;
- `duplicate --of <thread>`;
- `withdrawn`, which takes back the holder's unread alerts of the thread.

A space reads the threads of every space it reads, and posts only in those
it, or a space below it, took part in.
`link <thread> related` delivers a thread's new posts to your space. A thread that waits
for its holder keeps the space that opened it from cleanup. The user's
waiting threads fill the inbox. `shoal done`, and removal, close the threads
the space opened or holds, and tell the other side. `done --undo` and a
restore reopen them.

## Edits

```sh
shoal thread switch <thread>         # Your edits from now on are for it; --none for none
shoal edits [--thread <thread>]      # Your latest edits, numbered, with their threads
shoal edits claim 12 14 [--thread <thread>]
shoal edits unclaim 11
shoal thread add <thread> 12 14      # Into that thread, out of any other
shoal thread remove <thread> 12
shoal diff --thread <thread> [--since <post>]
```

Shoal records what your tools change in your worktree. Each hunk is an edit,
numbered in your space's own sequence. An edit tool's hunks are yours. A
command's hunks are yours, unless the user edited the same file while it ran,
which makes them `mixed`. What changed between your tool calls is someone
else's. A generated, binary or large file is one edit without hunks.

In a workspace, `thread switch` assigns your edits and mixed edits to an open
thread you opened or hold, even on another machine. The switch lasts until
the next switch or until the thread is resolved. In a space without a
worktree, reply directly with `shoal send`. Spaces without a worktree have no
edits to assign.

After a command, Shoal lists the mixed edits it left. It also names, once,
the untracked files that no checkpoint keeps: build output in a directory
holding a `CACHEDIR.TAG`, such as any Cargo target directory, and files over
100 MiB. `claim` makes edits
yours, with `--thread` for that thread. `unclaim` makes them someone else's,
for no thread.

`view <thread>` shows the edits made for a thread between its posts. A post's
alert sums up the edits since the sender's last post. `diff --thread`
prints them, and `--since` those since a post, as `view <thread>` numbers them.
`send --edits` points a post at edits, as `--code` points at code.

## Files

```sh
shoal files [space] [--path]
shoal files cp <space> [FILE...] [--id ID]... [--dir DIR] [--force]
shoal files add notes.md ['chart.html#Latency by region'] [--space S]
shoal files add --from <space> [FILE...] [--id ID]... [--space S]
shoal files rm [FILE...] [--id ID]... [--space S]
shoal done --attach report.md
```

`files add` copies files of at most 100 MiB into the space's attached files,
without telling its agents. `PATH#TITLE` gives a file a title. `files` lists
the attached files, and `rm` deletes copies. A removed space's files outlive
it for the retention period, and `shoal restore` gives them back. The
coordinator reads them with `shoal files <space>`.

A file of a space on another machine stays there. `files --path` prints a
path on this machine for each file, fetching those another machine keeps,
and fails naming a file it cannot fetch. `files cp` writes copies you own
into the current directory, or `--dir`, and refuses to replace a file
without `--force`. `files add --from` attaches copies of another space's
files to yours, or to `--space`, wherever either runs. `FILE` is a file's
name, and `--id` a file's record number. An alert or post names the
`files cp --id` command for each file another machine keeps.

## Completion

```sh
shoal done [space] [--summary TEXT] [--attach FILE]... [--keep-demos]
shoal done --integrated <workspace>
shoal done --undo [space]
```

`shoal done` records that the space's work is finished at its HEAD. Only
`done` records completion; a closed issue or a merged PR does not. `done`
notifies the coordinator. It closes the space's open
threads, and stops its demos unless `--keep-demos`. `--summary` ends the
notice with one line, of at most 512 bytes, saying what the work found; it
becomes the status line. `--attach` hands back anything longer.

With cleanup on, Shoal removes the space and the spaces below it after the
grace period (`[cleanup] grace_minutes`), stopping their agents. Cleanup is on
unless `[cleanup.done] enabled = false`, and `--cleanup` overrides it.

- A done workspace goes once every assigned PR has merged and contains HEAD.
- Without a PR, it goes once its files are clean and every commit is pushed,
  on the default branch, or on the branch it builds on.
- A done space without a worktree goes whatever PRs it watches.

A space that watches PRs stays while worktrees are stacked on one it writes but
does not work in, and that would go with it.

A done space goes whatever its work once another space holds its worktree, which
then stays. Threads it opened that wait, and pending proposals or pushes keep a
space. No hold does: to keep a child's worktree past its `done`, hold it from
your own space with `shoal worktree write w7 --reason <why>`, or
`shoal worktree read w7 --hold --reason <why>`. Shoal keeps a record of each
removed space, except a disposable one, with a workspace's checkpoint and
branch, and `shoal restore` reopens it. A space's `cleanup` section reports
cleanup and lookup failures, in `error`, `completion.error` and
`pr_watch.error`.

`--integrated <workspace>` records that another branch has that workspace's
work under new commits. Until its HEAD moves, its unpushed commits no longer
keep it. `--undo` withdraws a recorded completion and reopens the threads it
closed. Links and watches stay, and cleanup goes on as if `done` had not run.

Merged cleanup removes a merged workspace nobody has used for hours, whether
or not `done` ran, unless `[cleanup.merged] enabled = false`.

A thread goes at the end of the restore window once a removal leaves it one
holder or none. `shoal acquire s3/t2 --reason <why>` keeps a thread you
read whatever its holders, until `shoal release s3/t2`.

## Remove, restore and move

```sh
shoal rm <space>
shoal checkpoint --name "<what comes next>"
shoal restore <id>
shoal restore [workspace] --checkpoint [<number>]
shoal cleanup spaces
shoal cleanup --dry-run
shoal cleanup caches
shoal cleanup outputs --dry-run
shoal cleanup outputs s3
shoal cleanup outputs --machine m2 --dry-run
shoal cleanup caches --machine m2 --repo project --dry-run
shoal move <space> --machine <machine> --yes
shoal move <space> --ssh <host> --yes
shoal move <space> -o - --yes | ssh <host> shoal restore --from -
```

Removing a space first removes the spaces below it. It lists them and asks, as
it asks what to do with unmerged work. `rm` returns once its checks pass and
removes the space in the background. A later failure arrives as a message, and
`--wait` waits for the removal. Shoal tries a removal that failed or stopped
after its checks again until the space goes, unless an agent starts there.

A checkpoint keeps HEAD and unsaved files. Shoal also takes one when an agent
exits or is stopped. `restore --checkpoint` lists a workspace's checkpoints.
With a number, it returns to that checkpoint, after keeping the current state
in a new one. It refuses while another command runs in the workspace.

`restore <id>` reopens a removed space below the space it was below, and
resumes its agents; `--no-resume` leaves them for `shoal resume`. The picker
lists local records. By ID, restore reopens the space on the machine that
keeps its record. `--focus` attaches this terminal to the agent there.
`--parent <space>` opens it below that space, or at the top level with
`--parent 0`. An agent needs control of the recorded and chosen parents. When
a space's `intermittent` machine is offline, `restore <space>` takes the space
over here, from the copy the hub keeps, as the space's `admin` permission
allows.

`cleanup spaces` removes every space that automatic cleanup would remove,
without waiting for its idle delay. `--dry-run` lists those, and says why each
other space stays.

`move --machine` moves a space to another machine of the same network,
under its ID and number; `--recursive` moves the spaces below it too.
`move --ssh` moves a space, with the spaces below it, to a machine `ssh`
reaches. Both resume its agents there unless `--no-resume`. With `--keep`,
they copy the spaces instead. An agent's move of its own space starts once its
turn ends, and the agent continues there. `restore --from` opens the spaces
that `shoal move` wrote to a file. `--parent` places each package's top
space. The spaces below keep their parents from the package.

`cleanup outputs` resets local workspaces you control to the seed build,
largest first, from 1 GiB of estimated savings. Name spaces to include smaller
or missing outputs. Only a running
`shoal run` protects the worktree’s outputs. Agents, terminals and queued
runs allow resets.
Use `--dry-run` to see sizes and what keeps a worktree busy.

Use `--machine m2` on `cleanup outputs` or `cleanup caches` to preview or
apply cleanup on a joined machine. Check the paths, savings, skip reasons
and free bytes with `--dry-run`. Without a terminal, `--yes` accepts a fresh
plan. If the result is unknown after disconnect, preview again before retrying.

Other forms of `cleanup`, `restore --from`, `move --ssh` and `move -o` follow the space's
`admin` permission. `move --machine` needs none, except for a `--keep` copy of
your own space.

## Branches

```sh
shoal repo sync
shoal conflicts [<branch>]
shoal branch base [set <workspace or branch> | clear]
shoal branch create <name>
shoal branch create --head
shoal branch ls [--merged | --unmerged] [-r REPO]
shoal branch delete <branch>... [--force] [-r REPO]
shoal branch delete --merged [--yes] [-r REPO | -s SPACE]
shoal refresh [<workspace>]
shoal merge [-s <space>]
shoal merge [pr | pr12 | <url>] [-X merge|squash|rebase] [--message M] [--auto] [--delete-branch]
shoal merge <worktree> --into <worktree> [-X merge|squash|rebase] [--message M]
shoal unmerge [-s <workspace>]
```

The daemon keeps the local default branch in sync with its remote, within
about a minute. `repo sync` syncs it at once, also in the registered checkout,
where `git fetch origin main:main` is refused. It never pushes, and never
changes a workspace's branch. Other workspaces' branches are shared refs; a
pushed one is current as `origin/<branch>` after a sync.

`shoal refresh [workspace]` brings a workspace that holds nothing of its own up
to date with what it was made from:

- a branch fast-forwards to its upstream or the branch it builds on;
- a workspace at a commit moves to its PR's head or its branch's tip;
- a copy takes its live source's files again.

When the workspace has work of its own, `refresh` refuses and names what deals
with it.

`conflicts` checks committed HEAD against the base workspace's branch, else
the local default branch, or the branch named. It never touches the worktree.
Exit 1 lists the conflicting paths. It also lists, under "Changed on both
sides", a file both branches changed that the repository marks as holding a
number each change picks, such as a migration. Without an assigned PR, the
watch reports a `merge_conflict` when the check newly fails, until the space
is done.

`branch base` shows the branch a workspace's diff and reviews compare with,
and the workspace it stacks on. `branch base set` takes a workspace or any
local or remote branch, and stacks on the workspace that owns that branch.
`clear` compares with the default branch again. Neither moves HEAD. After a
manual rebase onto another branch, such as `git rebase main`, name it:
`shoal branch base set main`.

`branch create` gives a workspace at a commit, such as a fork PR's, a new
branch at its HEAD that no local or remote branch has, so it can push and open
a PR. A fork PR's branch keeps the fork's commits, the new PR's default body
says `Builds on #<number>`, and the fork's PR stays linked as related.
`branch create --head` instead gives a fork PR's workspace the branch
`pr-<number>`, whose `git push` and `pr open` update that PR's head in the
fork, as the `push` permission allows; it refuses a PR that does not let
maintainers push. Add commits there rather than rewrite the contributor's.
Should the fork refuse a push later, `branch create <name>` gives the workspace
a branch of its own.

`branch ls` lists the forge's branches of the space's repository, or of the
one `--repo` names. Each row says whether the default branch has the branch's
changes, which open PRs it heads, and which workspace it belongs to.

`branch delete` deletes branches on the forge, never local ones, as the
space's `push` permission allows. It deletes none while one of them is the
default or protected, in an open PR, or an active workspace's branch outside
your scope. Without `--force`, it also deletes none while one has changes the
default branch lacks.

`branch delete --merged` selects only known merges. It skips the default
branch, protected branches, heads and bases of open PRs and branches of
workspaces until removal. Give no names or `--force`. Shoal lists the
branches and asks first. Pass `--yes` to skip the question. Agents and
scripts without a terminal need `--yes`, as does `--json`. An empty
selection succeeds without asking.

`merge` merges a space's work. It merges the one open PR linked as assigned or
opened, on the forge. Without one, it merges a workspace's committed branch
into the default branch, locally. Several open PRs, or a space with
neither a worktree nor a PR, refuse it; closing the PR lets a workspace merge
locally. A PR, such as pr12 or 12, or its URL merges that PR, and `pr` alone
the assigned one.

A PR merges by `-X`, else by `[merge] method`, else by the repository's
default. `--message` sets a squash merge's commit message. `--auto` merges the
PR once its checks pass, and `--cancel-auto` withdraws that. A local merge
takes `-X` and `--message` too, squashing or rebasing the branch onto the
default branch, and `--push` or `--no-push`. A flag of the other path is
refused. A local merge goes on after a daemon restart, and an alert then
reports its end. `unmerge` undoes a workspace's latest local merge while the default
branch is unpushed.

`merge w12 --into w3` merges worktree 12's committed branch into worktree 3's,
in worktree 3, and brings worktree 12's uncommitted files there as uncommitted
changes. It takes `-X` and `--message`, and needs write access to worktree 3
and read access to worktree 12. It changes nothing when it conflicts or
touches worktree 3's uncommitted files.

Where the repository's committed config turns on `[merge.queue]`, `merge` of a
PR, and `--auto`, add the queue's label with the user's login instead of
merging, and `--cancel-auto` removes it. `-X` with another method than
`[merge] method`, `--message` and `--delete-branch` are refused, and so is a
local merge: open a PR with `pr open` and merge that. Only an open PR that is
not a draft and merges into the default branch is queued. A label that counts
at the PR's current head stays; any other comes off and goes on again, at the
end of the queue. A PR's status line says `queued` while the queue holds it,
and `in batch` once the queue tests it in a batch. `shoal status pr:queued`
lists the queue in order. A PR that leaves the queue unmerged loses its
label and gets a comment that says why.

Unless a workspace process's `merge` permission is `direct`, its `merge` or
`unmerge` first exits 2 with `approval_pending` for the PR's or branch's
current head. After approval, the same command at the same head proceeds
once; a new commit needs a new request. `-s` acts on a space below. A merge
that pushes asks for confirmation on a terminal, and `--yes` gives it.

## Ports

```sh
shoal catalog port
shoal leases port
shoal acquire ports/web [--port N] [--reason "purpose"]
shoal release ports/web
```

`catalog port` lists the configured names and defaults. Repeating a
reservation returns the same port. The returned `port` is the reserved one.
Exit 2 with `reserved: false` is a conflict and a suggestion, not a
reservation; repeat the request with `--port <suggested_port>` to reserve
that port. New reservations do not change the environment of running
commands.

`acquire` and `release` take the path `shoal view s12/catalog` and
`shoal view s12/leases` show a lease by, such as `s12/ports/web`; without the
space, it is your own space's. A pool, a kind, such as `shoal release sims`,
and a bare `shoal release` name several: they list each lease and ask, and
need `--yes` without a terminal.

Reservations and leases outlive the command that made them. An agent's
simulator leases, containers and resource permits end with the agent, when it
quits or is stopped, but not while it sleeps. The user's stay until released.

## Resource pools

```sh
shoal catalog resource
shoal leases resource
shoal acquire resources/devices/tests [--member M] [--mode read|write] [--queue]
shoal release resources/devices/tests
```

The result names the leased `resource`. Each semaphore lease takes one
permit. The same name, here `tests`, returns the same lease, and
`resources/devices` alone names the lease `default`. `--name` also gives the
name. `shoal release resources/devices --yes` frees every lease you hold in
the pool. Use is cooperative.

A busy request exits 2. `--queue` waits, without a time limit, until the lease
is granted or its approval denied. Queued requests take capacity in order of
arrival, and stopping one gives up its place. While others are queued, a
request without `--queue` is busy.

An `rwlock` resource has shared readers and one exclusive writer. `--mode`
picks one, write by default. `read_available` and `write_available` give its
capacity. To change mode, release first.

## Simulators

```sh
shoal catalog sim
shoal leases sim
shoal acquire sims [--queue]
shoal acquire sims --clean --reason "Verify first-launch permission prompts"
shoal release sims/default
```

`catalog sim` lists the configured profiles and the installed runtimes.
`acquire sims` returns an exclusive lease on a device, with its `udid`. Use the
`udid`: simctl's `booted` selector can name another workspace's device. Exit
2 means capacity is busy.

Shoal manages its own devices, and normal reuse keeps their apps, data and
settings. `--clean` erases the device and records the reason in an audit
trail; it refuses while a lease is held.

## Containers

```sh
shoal catalog containers
shoal acquire containers [--reason "purpose"]
shoal leases containers
shoal release containers
```

A repository can name a Compose file in `[containers]`. Then
`acquire containers` reserves its named ports and starts the workspace's own
Compose project. It returns the services with the ports they published.
Repeating it returns the running project. Exit 2 means a port it reserves
waits for approval, or its preferred port is taken.

`release containers` stops the containers and keeps their volumes and ports.
Removing the workspace removes them with their volumes. With
`start = "setup"`, they start once setup readies the workspace, before its
post-setup hook and agent. An agent that starts there starts them when they
are stopped. Spaces without a worktree have no containers.

## Secrets

`shoal catalog secret` lists the configured secrets and which need approval.
A tool whose secret needs approval fails with the request to make:
`shoal acquire secrets/NAME --reason "purpose"`. The value never reaches the
agent's environment. `shoal release secrets/NAME` gives up the grant.

## Demos

```sh
shoal demo ls                      # Configured and running demos
shoal demo start                   # The repository's only configured demo
shoal demo start web               # A configured demo by name
shoal demo start tui -- ./target/debug/app   # Any command, named tui
shoal demo start site --preset web -- npm run dev
shoal demo screen tui              # What the demo shows now
shoal demo send tui $'q'           # Type into it; $'\r' is Enter
shoal demo stop tui
```

Shoal keeps a demo's command running and restarts it when it exits. It tells
the user how to open the demo, and `shoal demo open` and the inbox open it
for them. Spaces without a worktree have no demos.

A preset prepares what the demo needs:

- `server` reserves a port and passes it as `PORT`.
- `web` does the same, for a page opened in a browser.
- `simulator` leases the workspace's simulator and passes its UDID as
  `SHOAL_SIM_UDID`.

`shoal demo open NAME --workspace W` reaches a `server`, `web` or `simulator`
demo that another machine of the network runs. It forwards the demo to a port
of this machine and prints where, until stopped. For a simulator demo, that is
its viewer: a page that shows the device and takes touches. A terminal demo there
opens in the calling terminal as `shoal attach` does, so it needs one.

## Triggers

```sh
shoal trigger ls [--repo R]   # Source, paused or active, next firing, last run, issues it waits on
shoal trigger pause <name>    # It fires, and launches a queued run, no more until resumed
shoal trigger resume <name>   # It counts its times from now; those it missed never run
shoal trigger run <name>      # Fire it now and print each run's outcome
shoal trigger run <name> --payload issue.json --header X-Forgejo-Event=issues
```

A trigger, `[triggers.NAME]` in a repository's config or the global config,
starts an agent when its source fires. A source is, for example, a timer at
set times, an HTTP request to the trigger's webhook route, an issue with a
label or a space's blocker that no space has worked on for a while, or an
open PR with a label or a requested reviewer. An unfinished space owns its
assigned issues. A plan space also owns its starting issue. Queued work counts
before the agent starts. The agent starts as the user's `shoal start` would:
through the agent queue, in a top-level space, with its mode's permissions.

The commands act on the triggers of the repository you act in, or the one
`--repo` names, and the global config's. They change a trigger's runtime
state, never its config. `ls` is open to every space. `pause`, `resume` and
`run` follow the `triggers` [permission](#permitted-actions).

`run` prints the run's outcome, or the filter condition that dropped it. An
`unowned_issue` trigger fires at once for each issue it matches while
unowned, and a `pull_request` trigger for each PR it matches; `run` prints
each run.
`--payload` and `--header` give a webhook trigger the request to fire with,
without its signature.

## Builds and tests

```sh
shoal run                       # The configured commands
shoal run test -- -p api        # A configured command, with arguments
shoal run -- cargo build        # Any command
shoal run --now test            # At once, whatever memory is free
```

After you change into a child worktree, `shoal run` lists its commands.
Outside all worktrees it lists global and built-in commands.
`shoal run test` runs the selected workspace's command at its root.
`shoal run -- cargo test` keeps your directory inside that worktree.
Use `-w .` to run at your own workspace's root from a child.

`shoal run` waits until the memory the command's earlier runs used is free,
so the builds on the machine take turns: a configured command's runs share one
estimate under its name, and `shoal run -- …` goes by its exact arguments.
While it waits, it prints what it waits for and `shoal queue` lists it. Under
memory pressure Shoal stops the lowest-ranked work first, and a space's
commands before its working agent; a stopped command raises its estimate and
runs again once that fits, however often it was stopped, keeping its place in
the queue. Higher-ranked work may pause a command, or
stop it where a pause frees no memory; a paused command resumes once it fits. Run builds
and tests this way, a long one in the background, since one may wait longer
than your tool's timeout. `--now` follows the space's `skip_queue`
[permission](#permitted-actions); a run it or `shoal queue start` started keeps
its memory from higher-ranked work. `shoal log` shows each run's peak memory.
A command that runs three times its expected duration, and 5 minutes beyond
it, alerts you once. Shoal leaves it running; end the `shoal run` process
that follows it to stop it.

A run in your own workspace belongs to the workspace, not to the
`shoal run` process: Shoal runs it in a runner of its own, and the process
follows it, printing its output and exiting with its exit code. You may end your turn while a command runs in the
background. Shoal may stop you while you are idle, and the run goes on; once
it ends with nothing following it, its result arrives as an update, with its
exit code and the files that hold its output. An interrupt of the following
process, `shoal queue cancel`, `shoal stop`, `shoal done` and removal end a
run. `--attached` runs the command in your own process instead, as do a run in
another workspace and standard input that may carry input, such as a pipe;
such a run ends with its caller and sends no update.

A command that the config's `[ci.attest]` names attests a CI check: a run of
it in full, without arguments after `--`, that succeeds at a committed HEAD
with nothing uncommitted posts `shoal/attest/<check>` on that commit, and the
check's CI job skips its steps there. Run it after you commit, and push that
commit.

## Processes

After a tool call, Shoal names the processes your space's commands left
running after their parent exited, such as a failed test run's servers.
`shoal stop --leftovers` stops them. `shoal stop --processes` stops every
process of the workspace that Shoal does not track, never the agent or its
shells. `shoal setup` reruns the configured setup command and post-setup hook;
`shoal setup w12` runs them in worktree 12, whichever space holds it, on this
machine if it has the worktree or a replica, else on the worktree's home.
`--machine` names another joined machine.

## Daemon

Installing, starting, stopping and restarting the daemon, and `shoal update`,
follow the space's `daemon` [permission](#permitted-actions). On the hub or a
machine joined to one, `shoal update` has the hub roll the release out: every
connected machine stages it, then switches with the hub. It returns once the
rollout is recorded, with each machine's stage, which `shoal network ls` also
shows. Stopping the daemon stops every agent.

While a stop or restart waits for the daemon's own work, commands that start
more work, such as `shoal rm`, wait. They run on the next daemon after a
restart, and fail after a stop. Agents' other `shoal` commands fail while the
daemon restarts.
`shoal config reload` applies the config on disk without stopping anything.
Startup and reload skip invalid fields or sections; malformed TOML makes a
file absent. Valid settings still apply, and skipped values use lower layers
or built-in defaults, including permissions. Reload retains no stale values.
The reload command prints the current errors on every call. The daemon
alerts you about skipped settings and how to fix them, once per
unresolved error while it runs. It leaves your files intact. Repair them,
check them, and reload global files again; repository and worktree files apply
on the next read. Shared config and shared repositories' local config sync
the original text, including invalid edits and their fixes.
`shoal config check` reports each error of the global and shared config, of
the Lua files of Shoal's Rex server and of the space's repository config, or
`--repo`'s, and applies nothing. `shoal config reload` also reloads the Rex
server's Lua files, and on an error keeps its previous config.
`shoal config check FILE` checks one file where it sits, such as a
`.shoal.toml` before it goes into a PR. Either exits 1 on an error.

`shoal daemon slow` lists the daemon's work that took longer than 100ms, such
as requests and background passes, the newest first, with where the time went:
store, gates, subprocesses or hub calls. `--since 10m` limits how far back,
and `--machine` reads another joined machine's.
An agent sees the work of the spaces it sees and that of no space.

`shoal daemon dump` prints the store's change log as JSON lines, the oldest
entry first: `--since` a sequence number, `--space` and `--class` narrow it.
`--records` prints the records the store holds now, and `--database FILE`
saves a copy of the store. Each follows the space's `read_store`
[permission](#permitted-actions), since the store holds every space's records.

`shoal pause` stops all work on the machine until `shoal unpause`, even
across restarts. Every agent stops with its session saved, and spaces with
something to do continue on other machines of the network. An alert names where
each space went. Only the user's own terminal pauses or unpauses a machine.

`shoal caffeinate <level>` puts a `keep_awake` level in effect, whatever the
config says, until `--for` or `--until` gives, or else until the machine next
wakes. Only the user's own terminal caffeinates a machine.

## Python

Python that an agent runs can `import shoal`, which runs these commands and
returns typed values:

```python
import shoal

for branch in shoal.branch.ls(merged=True):
    print(branch.name)
for run in shoal.rpc.ci.list(pr="pr12"):
    print(run.url, run.state)
```

Each command is a function at its path. Its positional arguments stay
positional, and each flag is a keyword argument of the flag's name. A failure
raises `shoal.ShoalError` with its `code` and `message`, an approval the command
waits for raises `shoal.ApprovalPending` with the request, and a denial
`shoal.ApprovalDenied`. `shoal run <name>` returns a `shoal.Passed` with the
exit status and what the command printed. `shoal python path` prints the
directory to put on `PYTHONPATH` elsewhere.

`shoal.rpc` calls Shoal's public API over one `shoal rpc` process, which it
starts on the first call, instead of a command per call. Its functions
follow the API's methods, such as `shoal.rpc.threads.post("s3/t2",
text="Done")`, and raise `shoal.rpc.RpcError`. `shoal.rpc.follow(topics)`
iterates over updates until `close()`, and `shoal.rpc.start(function, ...)`
returns a call that `cancel()` drops. A write in flight when the process
ends raises `shoal.rpc.Disconnected` and is never sent again. A command
whose work `shoal.rpc` covers, such as `thread open` or `approvals`, has no
function in `shoal`; call its methods instead.

Pass `follow=True` to `shoal.log` or `shoal.alert.list` for an iterator.
This example closes the stream after reading one log entry.

```python
from contextlib import closing

with closing(shoal.log(follow=True, limit=1)) as entries:
    print(next(entries).id)
```

A program in another language can run `shoal rpc` and speak JSON-RPC on
standard input and output, as its caller. `shoal rpc --schema` prints the
methods as an OpenRPC document.

## Skill

`shoal skill` prints this skill. The daemon keeps the running version
installed in every AI tool's skill directory, and checks it before each agent
launch.
It also installs the skills of the sources `[machine.sources]` names, from Git
repositories or local directories. `shoal skill ls` lists each source with
its last fetch and error, and each skill in the tools' directories with its
origin: Shoal, a source, local or a clash. Any agent may run it, and
`--machine` lists another machine of the hub. A source with an
`instructions` table gives the user's instructions, which the daemon writes
into each tool's user instruction file, such as `~/.claude/CLAUDE.md`, between
markers that name the source. `skill ls` names the tools whose files hold
each source's section, and the source's files that no tool uses.

```sh
shoal skill add ./review-checklist.md --description "Check a PR"
shoal skill add ./ios-release [--source mac] [--yes]
shoal skill rm review-checklist
```

`skill add` writes a skill into a source itself: a Markdown file becomes the
skill's `SKILL.md`, and a folder brings its files. The name comes from the
frontmatter, else `--name`, else the file or folder name, and a description
the frontmatter lacks must come from `--description`; Shoal writes what it
supplies into the frontmatter. A Git source gets a commit pushed to its
branch, and every machine installs the skill at its next fetch, this one at
once. Adding a name the source holds replaces that skill once the diff is
accepted, or with `--yes`. `skill rm` deletes the skill from its source.
With several sources, `--source` or `[machine.skills] default_source` names
the one to change. Both follow the `skills`
[permission](#permitted-actions): under `propose`, the request shows the
diff, and once approved the same command with the same files proceeds.
