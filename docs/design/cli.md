# Command line

The CLI collects local input and presents results. The daemon resolves
targets, checks permissions and decides what changes. Keep that split so
an app and a command make the same request under the same rules.

## Adding a command

Use a named operation from `shoal-client` and import wire types directly
from `shoal-protocol`. For example, [demo screen](../../crates/shoal-cli/src/cli/commands/demo/screen.rs)
uses `demos::screen` both to find eligible workspaces and to send the
request. Its output is `shoal_protocol::demos::Screen`. A new operation
belongs in the client so other callers can use it too.

Declare the leaf's path, effect and output. The effect distinguishes reads
from actions for [confirmation](#confirmations). Use `cli::ui` for pickers
and prompts, including when adding a new way to select a target.

### Naming

- Keep space operations (`start`, `merge`) and shared verbs (`view`, `send`)
  at the top level. Extend shared verbs when adding a linked item kind.
  Where a verb selects linked items, take the item directly (`view ci2765`),
  its kind (`view ci`) or all linked items (`view`). `acquire` and `release`
  take the path `view` shows a lease by, as in `acquire ports/web`.
- Group other actions by subject, as in `pr close` and `ci ls`. Use `ls` or
  a descriptive noun for printed lists. Reserve `list` for pickers.
- Use *space* and `--space` for commands that work with or without a worktree.
  Use *workspace* and `--workspace` for operations that need a worktree.
- Choose short, unique names. Remove old spellings on rename. Give frequent
  flags consistent short forms and reserve each for one long flag.

## The process's environment

Read the environment once at startup, including for completion. Pass launch
values and the environment through the command context. Keep using its
client so later requests carry the caller's scope and any grants the
command received. A change of scope needs a client for that scope.

Set child variables on `Command`. Strip private launch values, daemon
handoff data and Git repository variables so a child cannot accidentally
repeat the launch or operate on the parent's repository.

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

A machine that joined no network has no number, and `m.` names it; see
[member numbers](hub.md#member-numbers).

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
| review | `pending`, `finished`, `cancelled` |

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

A filter after one entity makes a set of it alone, which holds the entity
while it is in that state: `pr42:merged`, `s3/review2:finished,cancelled`.
`ci2765:-queued:-running` holds the run once it ended, while
`:-queued,running` also keeps one that runs. The filter follows the entity
itself, never the owner before it. A command that acts on a set does nothing
where the entity is in another state. An entity that is gone, or whose state
cannot be read, is refused, so an empty set always means another state.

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
| space | `name`, `state`, `mode`, `worktree`, `priority` |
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

`leases` holds every lease of a space, and each kind of lease has a section
of its own: `ports`, `sims`, `containers`, `resources`, `repos` and
`secrets`. An overview sums up only `leases`, so no lease counts twice, and
names the kinds among its other paths. The words after a kind name one lease,
then a value of it:

| Path | Names |
|---|---|
| `s12/ports/web` | the port `web` |
| `s12/ports/web/number` | its number |
| `s12/resources/devices` | each lease in the pool `devices` |
| `s12/resources/devices/tests` | the lease `tests` in it |
| `s12/resources/devices/tests/member` | the member it leases |

The words have fixed places, so a pool, a lease in it and a value never
stand for each other, whatever their names. Lease names hold only letters,
digits, `-` and `_`, so a path needs no quoting. A lease path without
entities, such as `ports/web`, is the current space's, so it copies between
spaces. Outside a space, a terminal picks one. A machine's `ports/web` is the
lease of that name in each space the caller reads. A value of it is refused,
since several spaces may hold one.

What a space may acquire is a section apart from what it holds: `catalog`,
whose entries are a kind, or a kind and a name, as in
`s12/catalog/ports/web`. `history/sims` holds the requests for clean
simulators. An overview leaves both out, since neither says what the space
holds now, and the catalog of simulators asks the device tools.

A lease that waits for approval shows as its request, which leaves out the
definition the request is bound to. That definition can name where a secret
is kept.

A `,` between two `/`s names siblings, each a path of its own:
`s:blocked,waiting/name,priority` is `s:blocked,waiting/name` and
`s:blocked,waiting/priority`, and `s3/pr,i` is `s3/pr` and `s3/i`. A `,`
after `:` keeps either state, as in Sets. Paths given together, as
siblings or as separate arguments, name one set: each entity once, however
many paths reach it, with every property a path names of it. So
`shoal view m/name m1/memory/free` shows one row per machine, and only
machine 1's row has its free memory. A word that names no member of the
kind is refused before anything resolves, naming the properties, sections
and steps the kind holds. So is a word after a property, such as
`m/name/s`, naming the property the path ends at.

### Conditions

A step, or one entity, takes either `:` filters or a condition in brackets,
never both:
`s[priority>80 & !done]`, `m[memory/free<2GiB | paused]`. Quote a
condition in the shell. A condition holds:

- a state of the step's kind, from the table in Sets;
- a property that is yes or no, such as `worktree`;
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
out with a note, as a member of a source that only partly listed is. A
named entity, as in `pr42[checks="passed"]`, refuses the set instead. A
PR's checks and reviews are read apart from the PR, so one failed read
leaves only its own property unread. `conflicted` is unread too while the
forge has not worked out whether an open PR merges.

A set without members is an answer, not a refusal. A command that acts on
a set resolves it once and lists the members by selector. After
confirmation it acts on exactly those, by their IDs, so an entity that
joins the set meanwhile is never acted on.

### Schemas

`shoal view <path> --schema` describes what a path names and what may follow
it, so nobody guesses a word. `shoal-selectors` builds the description from
the tables that parse, refuse and complete paths, so a property added there
appears in all of them. It holds:

- for an entity or a set, each property with its type, units, operators and
  a condition that compares it, and the relative path of each section and
  step; for one entity, also the items it numbers;
- for an entity or a set, the filters and the condition it still takes, and
  for a set the filters it has by default;
- for a property, its type, units, operators and condition; for a section,
  how a path names one of its entries; for a lease, the values a path
  names.

A step whose records Shoal does not keep yet is left out. The description
reads no entity. It is the same for an empty set, and does not say
whether an entity exists or the caller reads it. Only `.` asks the daemon,
for the kind of the current entity.

The CLI adds the commands that take the path, with whether each only reads.
It finds them by the table that completes their arguments and the parser
that reads each argument, so a command is listed once its argument accepts
the path. An option that takes it, such as `--space`, is not listed, nor is
the branch of `branch base set`, which a space also names. A listed
command is supported, not permitted: it checks the caller's permission when
it runs.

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

### Views

`view` asks the daemon for a page of rows, one per entity its paths reach, with
what each path names of it. The client then reads the details and sections of
each row, a few at a time, so any client can render the same result through
`shoal-client`.

The number of entities decides the layout, whether a selector or a set names
them. One shows its details and several their status lines, so `s21/pr` shows
what `pr42` does when the space links only that PR. `--summary` and `--full`
choose one of the two. A set of several never opens a picker, so a command
prints the same on a terminal as in a script.

`--pick` asks for one entity. It lists the status lines of everything the paths
reach and shows the entity picked as if it had been named. The bare picker's
Ctrl-V runs it for the space's linked items.

JSON has the same shape for no entity, one or many. An entity whose forge or
machine cannot be read says why, and the others stay. Where the arguments name
one thing alone, its failure is the command's.

`--live` keeps a view current. The client asks the daemon to wait for a commit
other than the last one it read from, then reads the whole view again and
compares it with what it showed. A comparison misses nothing whatever changed
the view, across restarts too. It needs no state in the daemon, so the view ends
with its command. Some of what a view shows changes without a commit, such as
another machine's memory, so it also reads again after a while without one. It
waits longer between reads that ask a forge, and at least four times as long as
the last read took, so a slow view does not keep the machine busy.

The differences are typed changes, which applied in turn give the order of the
last read. A source or a read that fails removes none of the entities listed
before, since they may still be there. Only a refusal that names something as
gone ends the view, so the daemon does not call what another machine may hold
gone while the hub cannot be asked.

## Targets

An explicit target wins. A space command defaults to the scoped caller's
own space, then offers a picker on a terminal. Worktree commands instead
send the caller's canonical directory to the daemon under the caller's
scope. The daemon finds the innermost containing worktree across all local
workspaces before checking read access. It returns the workspace ID for
the operation to check under its usual permissions. A failed lookup or
denied request ends selection. Only a missing match offers a picker, which
lists each space with the worktrees it has access to, so a worktree that
only a holder reaches is among them.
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

Check every target before acting on any of them. Ask once and list what
each target loses. If an operation fails after work begins, continue
with the remaining targets and report failure.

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

Tab completion has a short deadline. Never start a daemon or open a
picker on Tab. Take fixed choices from the argument parser so help and
completion agree. Fetch records through scoped daemon requests, keeping
the same access checks as the command.

Selectors complete by the tables in `shoal-selectors` that parse them, so
completion offers only words that parse. A section's entries complete where
Shoal's records hold them, such as files, checkpoints and edits. Branches and
jobs complete nothing, since Git or the forge lists them. The daemon answers
as it answers `view` of the section, so a section the caller may not read
completes nothing. The shell needs a condition quoted, so completion takes
the word with its opening quote and leaves the quote open until the condition
closes.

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
`shoal rm s43` lists the spaces below `s43` and asks. A kind or a pool of
leases is a set too: `shoal release resources/devices` lists each lease it
releases, and releases those alone. Other actions act at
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

## Output

Keep the JSON contract independent of presentation. Declare the result
type in `shoal-protocol` for a wire reply or `shoal-client::output` for
a CLI-specific result. Review changes to the [output fixtures](../../crates/shoal-cli/tests/pins/output)
as changes to what scripts and the Python package read. Render human
output from the same values. Keep diagnostics off stdout and preserve
raw streams for commands that pass through bytes.

Run the pin tests with `SHOAL_WRITE_PINS=1` to regenerate fixtures after
an intentional change. See [Output](../reference/output.md) for format
selection and errors.

Generate the [Python CLI wrappers](../reference/apps.md#python) from
command definitions and output types. For example, `shoal branch ls --merged`
becomes `shoal.branch.ls(merged=True)`. Keep generated files out of Git.
The daemon installs the package so a wrapper still running after an
upgrade cannot overwrite the new version. The [RPC bindings](apps.md#bindings)
come from OpenRPC instead.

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
