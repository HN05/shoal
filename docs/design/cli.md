# Command line

This file covers how the CLI reads its environment, groups commands, selects
targets, prompts, prints, completes and shows problems. The CLI decides nothing a daemon request can
decide, as [AGENTS.md](../../AGENTS.md#crates) says.
[Workspaces](../reference/workspaces.md) says how commands select a space and
what `list`, `inbox` and `status` show. [Output](../reference/output.md) says
how commands print, and
[Installation](../reference/install.md#shell-integration) covers shell
integration and tab completion.

## The process's environment

The `shoal` process reads its environment once, as its entry point starts. The
CLI keeps it in the command's context, beside the launch values that the
process which started it handed down. It passes both to the code it calls,
which reads no variable itself. Shell completion reads the environment the
same way before it completes a word.

The context's client holds the scope the process inherited, and each request
it sends carries that scope. A grant to the command, such as an approval of
its permission or of reaching a space outside its scope, goes into that
client, so the command's later requests carry it. A command that acts in a
space's scope builds a client with that scope, and the code that follows
sends its requests through that client.

What styles every printed line, such as `TERM`, `NO_COLOR` and the locale, the
entry point keeps once at startup instead. Every print reads it, and most
prints have no context at hand.

A process the CLI starts inherits the CLI's environment without what was
handed to the CLI alone: its launch values, a daemon handoff and the Git
repository variables. The child's own values go on its command. No Shoal
process changes its own environment.

## Commands

Root help groups the commands by task. AGENTS.md's Command line rules say how
commands, flags and values are named.

Each command has one subject. `shoal resume` brings back a space's agent, in a
workspace or a chat, whatever state it is in. `shoal restore` reopens a removed
space or returns a workspace to a checkpoint. A restore resumes the reopened
space's agents through `resume`'s operation, in the same run, so the space comes
back in one command. `restore` refuses a space that is not removed and names
`resume`.

`shoal resolve` takes a conversation: a Shoal thread, or a PR's post that
belongs to a review thread. A Shoal thread resolves with an outcome, and a
review thread resolves without one. An issue or PR closes instead, as
[refusals](overview.md#when-shoal-refuses-a-request) say. `shoal send` takes
the same conversations. It posts in a Shoal thread, comments on an issue or
PR, or replies in the review thread of a PR's post. Given a space or a set of
spaces instead, it alerts each one's agent, as
[coordination](coordination.md#alerts-to-many-agents) says.

A workspace's and a chat's overview and sections come through one path. Both
thus show their links, completion, sessions and what waits for the user alike.
The daemon reads a status line's PRs on each request and keeps a failed lookup
on its PR, so one failure leaves the rest of the line.

## Selectors

A selector names one entity: its kind's prefix, then its number, such as
`s12`. Each prefix has one spelling, and `shoal-selectors` holds the closed
set of them:

| Prefix | Entity | Numbered |
|---|---|---|
| `s` | space | across the hub |
| `m` | machine | across the hub |
| `r` | repository | across the hub |
| `a` | alert | across the hub |
| `i` | issue | by the forge, per repository |
| `pr` | PR | by the forge, per repository |
| `ci` | CI run | by the forge, per repository |
| `t` | thread | per space |
| `ap` | approval request | per space |
| `post` | post | per thread, issue or PR, from 1 |
| `review` | review | per PR or space, from 1 |

`/` joins an owner and an item it numbers, and the owner keeps its prefix:
`r12/pr42`, `s3/t2`, `s3/ap2`. Without its owner, an item takes the owner
of the space a command acts in: `pr42` is a PR of that space's repository,
and `t2` a thread of that space.

A post or review follows the whole selector of what it belongs to:
`s12/t5/post3`, `r12/i42/post1`, `pr42/review1`, `s3/review2`. An issue's or
PR's body is its first post. Its comments and review comments follow in the
order their writers posted them, a review's comments once it was submitted, so
a newly submitted review never renumbers earlier posts. A review alone,
`review2`, is one of the reader's own space. A post names its thread, issue or
PR, since a space numbers several conversations.

A position that takes one kind takes a bare number as that kind's, flags
included: `shoal attach 12`, `--repo 12`, `--issue 42`. A position that
takes several needs the prefix, such as `shoal view ci2765` or
`--add-blocker i42`. A selector of a kind the position does not take, a
kind spelt out such as `space12`, and an owner that does not number the
item are refused before anything resolves, naming the form that fits.
A machine's or a repository's name, and an issue, PR or CI run's URL, also
select it where its kind fits; neither name may have a selector's shape.

Output always prints the prefix. Threads and approval requests share one
sequence per space, so `s3/t2` and `s3/ap2` never both exist. Each space that
takes part in a thread numbers it, so `s3/t2` and `s12/t5` may name one
thread, and output prints the reader's own number, as
[coordination](coordination.md#numbers) says.

### Sets

A kind without a number names a set. After an entity and `/`, it is the set
one step away: `m1/s` is the spaces on machine 1, and `i42/s` the spaces
that work issue 42. Alone, it is every entity of its kind that the caller
reads, or for a kind an owner numbers, the owner's in the space a command
acts in: `pr` is the open PRs of that space's repository. `shoal-selectors`
holds the closed table of steps:

| From | `/s` | `/m` | `/r` | `/pr` | `/i` | `/ci` | `/t` | `/a` |
|---|---|---|---|---|---|---|---|---|
| space | its children | its machine | its repository | PRs it links | issues it links | runs it links | threads it numbers | alerts it sent or received |
| machine | spaces on it | — | repositories registered there | via spaces | via spaces | via spaces | via spaces | its alerts |
| repository | its spaces | machines it is registered on | — | open PRs | open issues | queued and running runs | via spaces | its alerts |
| issue | spaces working it | via spaces | its repository | PRs that close it | its sub-issues | — | — | its activity |
| PR | the space owning its branch | via that space | its repository | PRs stacked on it | issues it closes | its runs | its review threads | its activity |
| CI run | the space owning its branch | machines that ran its jobs with Shoal's runner | its repository | its PR | — | — | — | its alerts |
| thread | spaces numbering it | — | — | — | — | — | — | alerts it caused |
| alert | its sender and recipients | — | — | — | — | — | — | — |

A space also steps to the approval requests it numbers, `s3/ap`. "Via
spaces" holds what the first step's spaces hold: `m1/pr` is the PRs the
spaces on machine 1 link.

`:` filters a set by its members' states, from its kind's closed set:

| Kind | Filters |
|---|---|
| space | `working`, `waiting`, `idle`, `stopped`, `queued`, `blocked`, `ready`, `done` |
| machine | `online`, `offline` |
| PR | `open`, `draft`, `merged`, `closed`, `passing`, `failing`, `pending`, `queued` |
| issue | `open`, `closed` |
| CI run | `queued`, `running`, `passed`, `failed`, `cancelled` |
| thread | `open`, `resolved`, `waiting` |
| alert | `unread`, `read` |

`-` negates a filter, `:a:b` keeps what matches both, and `,` what matches
either: `m1/s:-done`, `r12/pr:failing,pending:-draft`. A step may have a
default filter, which an explicit one replaces: `r12/pr` is `r12/pr:open`,
`r12/ci` is `r12/ci:queued,running`, and `r12/pr:merged` reaches past the
default.

A PR is `queued` while its repository's
[merge queue](links.md#the-merge-queue) holds it. When Shoal cannot read the
queue, the PR's line keeps its state, checks and review and says the queue is
unread. A set that filters by
`queued` lists a repository's queued PRs in queue order rather than newest
first, so `r12/pr:queued` reads as the queue. Combined with other PRs, as in
`r12/pr:queued r12/pr`, the queued ones come first, each once. A page after
a PR that has since merged or left the queue starts again at the queue's head,
since that PR's place is gone: it repeats members rather than skip the rest
of the queue. A CI run's
`queued` is its own state, which the merge queue does not touch.

### Chains and hierarchies

Steps chain, each mapping the set before it to a set: `m1/s:-done/pr/ci` is
the runs of the PRs that the spaces on machine 1 that are not done link. Each
step takes its own filters, and only an entity starts a chain, so
`m1/s/pr42` is refused. A step the table marks "via spaces" passes through
spaces as a shortcut: `m1/pr` is `m1/s/pr`.

Spaces, issues and PRs each have a hierarchy: the space tree, an issue's
sub-issues, and the PRs stacked on a PR, whose base is the PR's head branch.
`A//k` is `A/k` and the children of each member, recursively: `s3//s` is every
space below space 3 and `i42//i:open` the open sub-issues of issue 42 at any
depth. `..` goes up from each member to its parent: a space's parent space,
the issues whose sub-issue an issue is, and the open PR of the repository
whose head branch a PR bases on. Both are refused for a kind without a
hierarchy, such as `m1//m`. A hierarchy's records may loop, as sub-issue
sections can, so `//` steps from each member once. A step's filters apply
after its recursion, so `s3//s:blocked` reaches blocked spaces below ones that
are not.

The issue hierarchy is the forge's, read on each step with no copy kept, as
[the forge design](forge.md#sub-issues) says. A step or filter that needs the
forge of a repository only other machines register refuses an entity named in
the selector. It leaves out only the member an earlier step reached there,
with a note, and keeps the rest.

Several selectors given together name one set, each entity once. A set
lists by kind, then by owner, then by number, highest first. For issues,
PRs, CI runs and threads, whose numbers only grow, that is newest first;
spaces and alerts reuse freed numbers, so theirs is not. A request asks for a page of it: at most
`--limit` members, those after the member `--after` names. The answer says
how many there are and where the next page starts. A source whose listing
reaches its cap, such as a forge's newest runs, lists only its newest
members; the answer names each such source, since the set may lack older
members.

The daemon resolves a set through `shoal-resolver`, which checks that the
caller reads each entity it steps from and keeps only spaces, threads and
alerts the caller reads, at every step of a chain. Spaces on other machines
come from the hub's directory, which lists each one's assigned and opened issues and PRs, open
threads and pending approval requests; a set through them holds those
alone. Only a machine that registers a repository reads its forge, so
a step that reads the forge of a repository registered only on other
machines, such as its PRs or a PR's runs, is refused there. A
step whose records Shoal does not keep yet, such as the alerts about an
issue or the machines that ran a CI run's jobs, is refused, naming what is
missing.

The CLI parses a selector as it reads its arguments, and a request carries
the parsed value, which the daemon parses again. The daemon resolves a
selector through `shoal-resolver`, which reads each kind's records through
an interface its subsystem provides and answers only with what the caller
reads. Each resolved entity comes with its selector as the caller reads
it: without the owner the caller's space gives.

### Paths

A path names entities, then at most one member of each: a property, a
section or one entry of a section. Every step takes a `/`:
`s:blocked/name`, `m1/memory/free`, `s12/progress`, `s12/files/notes.md`.
The first word after the entities that names no kind starts the member.
Collections take plural words, such as `files` and `checkpoints`, and
individual concepts singular ones, such as `progress`, `diff` and
`memory`. Entity prefixes such as `s` and `pr` stay as they are.

`shoal-selectors` holds the closed table of each kind's properties, each
with its type: text, a number, a size in bytes, or yes or no. A word that
groups properties, such as `memory`, names each property below it.

| Kind | Properties |
|---|---|
| space | `name`, `state`, `mode`, `chat`, `priority` |
| machine | `name`, `state`, `agents`, `memory/free`, `paused` |
| repository | `name` |
| issue | `title`, `state` |
| PR | `title`, `state`, `checks`, `decision`, `conflicted` |
| CI run | `workflow`, `state` |
| thread, approval request | `name`, `state` |
| alert | `message`, `state` |
| post | `text` |
| review | `state` |

A section of named entries takes the rest of the path as an entry's name,
so a branch's name keeps its `/`: `files`, `branches` and `jobs` name
entries by their names, and `checkpoints` and `edits` by their
numbers. A missing entry is refused, naming the entries the section
holds. A word after another section is refused.

A `,` between two `/`s names siblings, each a path of its own:
`s:blocked,waiting/name,priority` is `s:blocked,waiting/name` and
`s:blocked,waiting/priority`, and `s3/pr,i` is `s3/pr` and `s3/i`. A `,`
after `:` keeps either state, as in Sets. Paths given together, as
siblings or as separate arguments, name one set: each entity once, however
many paths reach it, with every property a path names of it. So
`shoal view m/name m1/memory/free` shows one row per machine, and only
machine 1's row has its free memory. A word that names no member of the
kind is refused before anything resolves, naming the properties, sections
and steps the kind holds.

### Conditions

A step takes either `:` filters or a condition in brackets, never both:
`s[priority>80 & !done]`, `m[memory/free<2GiB | paused]`. Quote a
condition in the shell. A condition holds:

- a state of the step's kind, from the table in Sets;
- a property that is yes or no, such as `chat`;
- a comparison of a property with a literal by `=`, `!=`, `<`, `<=`, `>`
  or `>=`, on either side;
- `!`, then `&`, then `|`, from the tightest binding to the loosest, and
  parentheses that group.

A property is a path relative to each member, as in `memory/free`. Text is
quoted, as in `name="fix login"`, and compares only by `=` and `!=`, as
yes or no does with `true` and `false`. A number has digits alone. A size
has a unit, `B`, `kB`, `MB`, `GB`, `TB`, `KiB`, `MiB`, `GiB` or `TiB`,
and compares in bytes. A size without a unit, a number with one, and a
property of another type than the literal are refused. A comparison with a
value the member does not record, such as the free memory of a machine
that never reported it, does not hold, so `!` of it does.

A step that narrows its kind both ways, as `s:-done[priority>80]`, is
refused with the one condition that says both: `'s[!done & priority>80]'`.
A step that names a state, by a filter or in its condition, replaces its
relation's default filter. A condition that names none keeps it, so
`r12/pr[conflicted]` holds open PRs only.

The resolver reads a property only of a member the caller reads at that
step, so a condition finds out nothing a view of the member would not show.
It reads a space's properties from the facts sets read, and a machine's
from the hub's records. It reads any other entity's from its status line,
a few members at a time. A member whose properties cannot be read is left
out with a note, as a member of a source that only partly listed is.

A set without members is an answer, not a refusal. A command that acts on
a set resolves it once and lists the members by selector. After
confirmation it acts on exactly those, by their IDs, so an entity that
joins the set meanwhile is never acted on.

### Current entities

`.` names the innermost current entity: the current space, else the
repository of the registered checkout the working directory is in, else
this machine. Its kind is checked once it resolves. `s.`, `r.`, `m.` and
`pr.` name the current entity of one kind and are refused when there is
none: `r.` is the current space's repository, else the checkout's, and
`pr.` the one PR of that repository the current space links. `..` names
the current space's parent. A kind without a current entity, such as `i.`,
is refused.

A scoped caller's current space is its own, whatever its directory. The
user's is the workspace whose worktree holds the working directory. The
client sends its working directory, and the daemon, which knows the
caller's scope, resolves the selector to the entity before the command's
own request names it. The CLI passes the resolved PR URL even when the
command selects another space or repository. Queue commands look up the
resolved space ID in the pool and the machine queues.

### References in text

A post's or an alert's text names entities with any selector between double
brackets, sets and current entities included: `[[t5]]`, `[[m1/s:-done]]`,
`[[.]]`. A bracketed selector inside Markdown code is text. The daemon resolves
each reference when the text is written and sends it to each reader in the
reader's numbering, as [References](coordination.md#entity-references)
describes.

### Status lines

`shoal status` of a set, or of one entity of another kind than a space,
prints one status line per entity. The daemon pages the selectors as it pages
a set, then `shoal-resolver` describes each entity on the page as a variant of
`shoal-protocol`'s closed `Line` type, one per kind, with the facts its line
shows: a space's state, machine, own PRs and blockers, a PR's state, checks
and review, a CI run's failed jobs. Only the page's entities are read, a few
at a time, so a long set costs no more forge reads than one page. A line whose
state cannot be read, such as an item whose forge only another machine reads,
says why, and the other lines stay. The CLI lays the lines out in columns and
`--json` prints the typed lines. [Status lines](../reference/workspaces.md#status-lines)
shows each kind's line.

### Entity labels

`view labels` derives counts from the caller's visible entities. A label
has no separate registration or lifetime. The daemon checks access before
matching a related entity, reading its labels or counting it. Completion
and the picker read visible Shoal records and configuration without querying
forges or running Git. They omit reserved names and limit removals to the
target record or configuration layer.

The [selector states](#selectors) supply read-only labels with their usual
meanings. Machines also report their platform (`linux`, `macos`, `arm64` or
`x86_64`), hub role (`hub`), availability (`always-on` or `intermittent`)
and `paused`. A repository reports `shared` when its registration requests
clones. A worktree reports `dirty` or `clean` when Git can read the tree,
`detached` for a commit checkout and `replica` for a copy. Issues with an
assignee report `assigned`. A space's kind adds no label. Measurements
remain typed properties.

The daemon stores each space's and worktree's own labels. The
[configuration stack](config.md#one-schema-for-every-file) supplies the
other Shoal labels. Issue and PR labels stay on the forge. A forge label
can share a name with a state. Discovery shows both sources when present,
and a reserved filter matches only the state. No label changes
authority. See [label commands](../reference/workspaces.md#labels).

### Overviews and sections

A section is content an entity holds that is only shown, such as
`s12/progress`, or one of its entries, such as `s12/files/notes.md`.
`shoal-selectors` holds the closed set of sections and which kinds hold
each, so a section a kind does not hold is refused before anything
resolves. `shoal-protocol`'s closed `Content` type has
one variant per section with its typed payload, and each sums up as a count or
a line for an overview.

The daemon answers `view` of one entity through two requests. An overview
holds the entity's status line, how many entities each relation holds, which
`shoal-resolver` counts from the graph it resolves sets with, and a summary of
each section with content. A section read answers with one section's content.
A space's status holds several sections, so the daemon reads it once for all
of them and maps it to sections through a pure function. A section that cannot
be read says why in the overview, and the other lines stay. The CLI lays each
section out and `--json` prints the typed payload.

A section that holds a long list comes in pages: a diff by file, with the path
after which the next page starts, and a log by its newest entries. Space
pickers preview each candidate's overview through an internal command that
renders the overview of the space the picker's highlighted row names.

`view` of paths that name properties asks for field rows: a page of the
entities the paths reach, each with the value of every property a path
names of it, as `shoal-resolver` reads them for conditions. A row whose
properties cannot be read says why, and the other rows stay. `view` of
sets, or of several entities, prints their status lines. Paths that mix
properties, status lines and sections are refused, and so is a section of
each member of a set, which `view` shows of one entity at a time.

`shoal status <space>` prints the space's status line too. What a status
showed of one space besides is in its overview's fields and its sections, as
[Status](../reference/workspaces.md#where-a-spaces-details-are) lists. A field
belongs in the overview only when no relation or section holds it; the
worktree's own fields move to the worktree's overview once worktrees are
entities.

## Targets

An explicit target wins. A space command defaults to the scoped caller's
own space, then offers a picker on a terminal. Worktree commands instead
send the caller's canonical directory to the daemon under the caller's
scope. The daemon finds the innermost containing worktree across all local
workspaces before checking read access. It returns the workspace ID for
the operation to check under its usual permissions. A failed lookup or
denied request ends selection. Only a missing match offers a picker.
On a terminal the CLI names the inferred workspace and asks before
acting on it. Reads need no confirmation.
[Select a space](../reference/workspaces.md#select-a-space) gives the details.

An issue or PR also targets a space: as a URL in the space argument, or with
`--pr` or `--issue`. The CLI asks the daemon's
[item lookup](../reference/workspaces.md#find-the-spaces-of-an-item) for the
spaces whose own work the item is, and selects the one it finds or picks among
several, before the command's own request. The lookup searches every machine
and keeps the caller's scope, which the CLI cannot. A target that names an
item never falls back to the current space or a picker of every space, since
it says which space the caller wants.

`shoal diff` takes a PR as a target of its own instead: its URL or selector
names the PR whose diff the forge serves, so `diff` has no `--pr`.

An invalid target or other refused argument fails without a fallback, and
before any prompt for the omitted ones. A picker thus never stands in for a
mistyped target, and nobody answers prompts for a command that fails. The daemon
[settles](spaces.md#settling-a-start) `start`, and refuses what
its launch refuses before it leaves anything open. Each input a start refuses
whatever is picked is thus refused before a picker opens. A refusal that
depends on a picked space, whose repository decides the start's settings,
follows that picker.

The daemon enforces scope. Pickers, completion and operations on every
workspace keep the caller's scope.

### Several targets

A command that acts on several spaces checks every target before it acts on
any, so one it cannot take leaves the others as they were. It asks one
confirmation that names what each space loses. Once it acts, it goes on after
one fails and exits 1.

### The last space

`-` selects from a history of space IDs per command. The CLI keeps it in the
state directory, shared across terminals, so `attach -` works from a new pane.
The history only saves typing: it never fails a command or authorizes
anything. Scoped callers neither read nor write it.

`attach`, and every launch that shows an agent session here, such as `start`,
records the space once the session was shown and still runs: when the terminal
detaches, or at once for a host that shows it without attaching the terminal.
`attach -` thus returns to the session last left, not to one another terminal
still shows or one that ended. A focused `start` records the workspace once its
place hosts it, since a host may show the place before the workspace exists.
[The last space](../reference/workspaces.md#the-last-space) says what each
command records.

## Pickers and completion

Pickers and completion judge a space by the request its command would send for
it. Each request kind declares the one check it makes of the space it names,
with no default, such as a ready workspace or one where an agent runs. The
daemon judges the space by that check before the request's handler runs. It
accepts the space, refuses it with the check's reason, or finds it without
what the request acts on, which the handler answers.

A picker names the request its command sends. The daemon of each machine
judges that machine's spaces, by facts only it may have, such as where its
terminal hosts keep agent sessions. The picker leaves out a space without what
the request acts on, and lists a space the request refuses last, with the
reason. A command that acts on this machine's spaces in its own process asks
only this machine's daemon.

Every command declares that request, or that it sends none a space's offer
depends on. The declaration is a match over the command tree with no default
arm, so a new command cannot leave it out. Pickers and completion read the same
declaration.

Completion asks this machine's daemon for the request of the line typed so far.
It offers every space while the line does not parse yet. Each Tab runs the
installed binary and reads the daemon without changing anything, under a short
limit. It never starts a daemon or a picker, so Tab stays fast and has no side
effects. A debug build takes the limit from `SHOAL_TEST_COMPLETION_LIMIT_MS`,
which tests set to a generous value, so their completions do not depend on how
fast a busy daemon answers.

Completion offers the values that Shoal's own types, its settings, Git and
the filesystem define, without asking the daemon. A closed set of values,
such as an item's kind, lists them through its own type: its value enum, or
its value parser's possible values. Help lists them from the same place, and
parsing refuses any other. Values that are not a plain list get a completer in
the completion module instead, such as a priority's names, which leave out the
numbers it also takes. A value that refers to another value on the line, such
as `send --recommend`'s choice, completes from what the line typed. Free text
and numbers complete nothing.

`config set` and `config unset` complete the repository options and named
entries that `config show` reports. For global and shared files, they also
offer each key directly under `[machine]`. Serde supplies the field names
that `Machine` accepts, even when the file omits those keys.

Completion offers Shoal's records, such as threads, checkpoints, queue entries
and hub members, from the daemon request that lists them, and never reads the
store. The daemon decides what a scoped caller sees, and completion keeps only
the values that start with the typed word. Each candidate is the value the
argument selects the record by, described by what names the record for people,
as a space's number comes with its name. An argument that names an issue
completes the issues its space links; the forge's other issues do not
complete.

A position that takes selectors completes them as the grammar goes on.
`shoal-selectors` decides the words, and the daemon names the entities:

- A word without `/` completes to the selectors of the kinds the position
  takes, each described by its entity's name, and where the position takes
  sets, to each kind alone, such as `pr`.
- After an owner and `/`, it completes to the items the owner numbers, such
  as `r12/pr42` or `s3/t2`, to the steps toward kinds the position takes where
  it takes sets, such as `m1/s`, and for `view` to the owner's sections, such
  as `s12/progress`.
- After a set's `:` or `,`, it completes to the filters of the set's kind.

The daemon answers from its view and the records it keeps, never the forge or
the hub: the spaces and repositories the caller reads, its unread alerts, the
open threads and pending approval requests a space numbers, and the issues,
PRs and CI runs that the spaces of a repository link. An issue, PR or CI run
without its owner comes from the repository `--repo` names, else the
repository of the space a launch goes in, such as `--parent`'s, else the
space the command acts in, as a thread or approval request does. Where an
issue, PR or set names that space, only the daemon resolves it, so those
items do not complete. Machines come from the hub's member listing. The
grammar's words complete even when the daemon does not answer in time.

## Prompts

A prompt needs a person on stdin and stderr, and no JSON output. A flow that
shows details and then asks for a decision, such as a thread reply or an
approval, also needs stdout on a terminal. Redirected details thus never hide
what the user decides.

The CLI carries the key of each approval request it shows to the decision. A
number reused meanwhile thus cannot decide the request that replaced it, as
[Approvals](permissions.md#approvals) requires.

### Confirmations

A confirmation shows the action and asks `[y/N]`. Enter, `n`, end of input and
Ctrl-C cancel it, also after a tracked execution. Only an explicit flag, such
as `--yes`, skips it. A missed answer thus never destroys work.

Every command declares itself a read or an action, a closed type each leaf
command states. A read only returns. An action that acts on every member of
a set, such as `shoal rm m1/s:done`, lists each member by its selector and
asks, whatever the set holds. So does one that discards more than it names:
`shoal rm s43` lists the spaces below `s43` and asks. Other actions act at
once. `--yes` answers, however long the list, and is needed without a
terminal; the list is printed then too. `--force` only overrides a
protection that would otherwise refuse, such as unmerged work, and a list's
length never needs it.

A set where a command takes one entity selects its only member. None is
refused, and several open a picker on a terminal and are refused without
one, listing each by its selector.

A confirmation names what the action loses. The daemon refuses unsaved work the
confirmation did not cover, as
[Unsaved work](../reference/removal.md#unsaved-work) describes for removal.

### Offered fixes

When the fix for a failure is one command, the CLI asks the user `[y/N]` whether
to run it and continue. A refusal fails, naming the command. Without a terminal,
or with JSON output, the command fails the same way without asking.

## Output

Text output shows enum values through their `Display` and colors through a
shared palette of meanings, such as success. Only the CLI's presentation layer
applies them. JSON output and stored values stay plain.

The output format resolves once after parsing, so results, errors and prompts
agree. The format changes only what a command prints, and turns off prompts and
pickers with it. Where and how a command works follows whether it has a
terminal. [Format](../reference/output.md#format) gives the precedence.

The CLI builds every internal worker's command through one typed builder. It
passes the resolved state directory and output format explicitly, so the worker
reaches the caller's daemon and prints as the caller does. Hooks run without a
format.

Agent launches set `SHOAL_OUTPUT=json` unless the launcher carries a setting.
Shoal does not guess the format from the workspace or the terminal: people use
workspaces too, agents sometimes have terminals, and piped text output keeps
its meaning.

Each leaf command declares what it prints with `--json` through the type of
its arguments, a type of `shoal-client` or of the protocol. A program that
runs `shoal --json` thus parses the output with the library's types.

Dispatch hands a command's handler a context typed by the command, which
prints only the declared type or what converts into it, so printing another
type fails to compile. A worker the command runs, such as the one that
carries out a start, prints through that context too. A command that prints
several types declares an untagged enum of them in `shoal-client`, and a
streaming command such as `log` declares the type of one line. A development
build checks that the output reads back as the declared type.

[Machine listings](../reference/network.md#inspect-one-machine) wrap each
result with the selected machine. A stream can then identify the machine
on every line. Without a machine selector the CLI prints the result directly.

Golden files pin each command's output, named by its path, such as
`output/approvals/withdraw`: its JSON Schema and samples that take every part
of it. A change to the shape fails the test that names the command. The
samples file decides what the command prints: a test's builder writes the
samples of a few commands, and the rest are edited where they lie. A change to
a command's output edits its samples, and `SHOAL_WRITE_PINS=1` then writes its
schema anew. A command's pins are its own, apart from the daemon protocol's:
a change to a protocol type that a command prints fails that command's pin
too, so what the command prints changes only by a decision made in its
golden files.

A command whose JSON only Shoal processes of the same release read, such as
most of `shoal internal`, is marked as wire instead. `shoal internal events`
and `env` are pinned, since programs outside Shoal read them. A command that
prints no JSON, such as a hook or `shoal shell`, declares `Text`, which no
value converts into, and is marked as text. A command that passes another
program's output or a file's bytes through, such as running a command with
`shoal run` or `shoal forge download --output -`, prints them as they are: its
declared output is the JSON it prints itself. What every command prints the
same way in place of its output has one pin each, outside any command's
declaration: the JSON error, an approval the command waits for or was denied,
and a request the hub holds for an offline machine. A test walks the command
tree and refuses a leaf command that is neither pinned, wire nor text.

### The Python package

The Python package `shoal` scripts Shoal with the pinned commands' arguments
and output types. Each pinned command that is not hidden is a function at its
path, such as `shoal.branch.ls(merged=True)`. A group that runs without a subcommand,
such as `shoal release`, is a module that is called as a function as well.
Positional arguments stay positional, and each flag becomes a keyword-only
parameter of its name. An optional positional argument before a required one
becomes keyword-only too, as in `shoal.branch.rename("next", workspace=3)`.
The generator omits hidden flags. Each function also takes `stdin`, the text
or bytes a command such as `progress --steps` reads from standard input.
Without it, standard input is empty.

A call runs `shoal <path> --json` with its arguments as an argument array and
reads what it prints. The package never speaks the daemon's protocol, so
selectors, scope, the hub and approvals keep one code path, the CLI's. Each
object is a frozen dataclass, an optional field reads as `None`, a closed set
of values is a `Literal`, and each variant of a tagged enum is a class of its
own. The generator maps fixed-length arrays to tuples. When the schema
specifies a type for each position, the tuple keeps those types.

The package and the binary come from one release. A field the package
does not know raises at once, naming both releases. The
JSON error raises `ShoalError`, an approval the command waits for or that was
denied raises `ApprovalPending` or `ApprovalDenied`, and a request the hub
holds raises `Held`. A mode that prints what the command runs or fetches
instead of its output, such as `shoal run test`, returns a `Passed` with the
exit status and both streams.

For a command with `--follow`, the generator overloads the function on
`follow`. A one-shot call returns a list. With `follow=True` the caller gets
a stream of the same entries. The pin for `log` describes one line in both
modes. The pin for `alert list` admits either a list or one alert, so the
generator uses the single alert type for each line.

The first read starts the child. The stream reads stdout one line at a time
and checks stderr and the exit status at end of input. It gives the child a
temporary file for stderr so a full pipe cannot stall output. Closing the
stream or releasing the loop's iterator stops and reaps the child.

`shoal-cli` generates the package's modules from the clap commands and the
output types of the pinned commands, whose schemas the output pins hold. The
repository commits none of them, so a change to a command's arguments or
output changes no file of the package. Its runtime, which runs `shoal` and
reads JSON, is handwritten in `crates/shoal-cli/src/cli/python_package/shoal/`.
The package runs on Python 3.9, the version macOS ships. A test installs the
package as the daemon does and runs its Python tests against it.

`shoal daemon run` hands the daemon the generator, which the daemon runs as
it starts. The daemon adds the modules shoal-core embeds, such as
[`shoal.rpc`](apps.md#bindings), and writes the package into the state
directory when it starts and before each agent launch, which restores a file
anything removed or changed. When the generator fails, the daemon logs the
error and installs the package without the command modules. The wrapper only names the directory on the
agent's `PYTHONPATH`: a wrapper that an upgrade leaves running would otherwise
write an older package over a newer one.

Its subpackage `shoal.rpc` calls the [public API](apps.md#the-public-api)
instead, over one `shoal rpc` process per caller, as
[the Python runtime](apps.md#the-python-runtime) describes. The package moves
there: a command's function goes once public methods cover what it does. The
generator's list of superseded commands names each with the methods that
replace it. The [apps reference](../reference/apps.md#moved-to-shoalrpc)
maps the old calls to the new.

`shoal shell` prints text in every format, because a shell reads it, not a
program.

Progress during a silent wait belongs to the CLI, as
[Progress](../reference/output.md#progress) describes.

## The picker of what needs the user

Bare `shoal` is the one place to see what needs the user and the work going on.
It is one picker with three views: the inbox, the spaces and recent alerts.
`inbox` and `list` open it on their own view.
[List](../reference/workspaces.md#list) and
[Inbox](../reference/workspaces.md#inbox) say what each view shows.

Each view binds only the keys that act on its rows. A key means the same in
every view that binds it, and the header lists the keys by how often each is
used. Acting on a row runs the command that handles its kind.

The inbox lists only what needs the user. Items that only report status stay
out. An idle agent is one, since it may wait for PR activity rather than the
user.

## Problems

Shoal has no diagnostic command. Each problem shows where the user looks and
names the command that resolves it:

- a failing command's error says what to run;
- the inbox lists failed workspaces and untracked worktrees;
- the daemon checks its environment when it starts or reloads its config, and
  records an alert for each problem.

Repair is a request the commands that need it send, such as
`worktree add --adopt` and `setup --skip`. Every command reports an
unreachable or mismatched daemon itself. [Recovery](../reference/daemon.md#recovery) gives the checks and the
repairs.

## Shell integration

The Rust binary chooses every path the shell moves to, such as
`<root_dir>/<repo>` after a removal. The Bash and Zsh wrapper only changes
directory, and never evaluates repository code.

`shoal done` does not move the shell. Cleanup removes the worktree later, and
the shell moves once it is gone. When cleanup removes the shell's directory or
a pending destination, the shell moves to the nearest directory above that
still exists, after the command or at the next prompt. This recovery needs no
daemon and is off for scoped callers.
[Navigation](../reference/install.md#navigation) gives the details.

A scoped process's shell, such as an agent's, never moves, so `shoal shell
init` gives it no integration. An agent's tool can replay the user's startup
functions in each command, in another shell or before the space's `TMPDIR`
exists, where the wrapper would only fail.
