# Quay

This file covers Quay, Shoal's graphical and terminal client: its
architecture, its screens, the toolkit of each platform, its cache and its
crates.

## Architecture

### Quay is only a client

Shoal is Quay's only backend. When Quay needs something of Shoal, it goes
into Shoal's protocol or `shoal-client`, never into a service of Quay's own.

- On a machine that runs Shoal, a client connects to the local daemon's
  socket as the user.
- The iOS and iPadOS apps and the web client run no daemon. They reach Shoal
  through Shoal's [gateway](gateway.md), each install signed in as a device.

### One core, thin shells

One Rust core serves every client. It holds an Elm-style model, the
messages that change it, and `update`, which applies a message. `update`
does no I/O: it returns effects as values, and a runtime or the shell runs
them and reports each result as a message. The core has no UI and no async
runtime, and it builds for `wasm32-unknown-unknown`.

For each screen, the core computes a view model: what to show, already
sorted, filtered, grouped and formatted, with the actions available. An
action carries the message that does it. A shell only lays the view model
out in its platform's conventions and sends messages back. Four shells stay
cheap because none of them decides anything.

The core splits its effects by who runs them. Daemon effects, such as a
subscription or a write, go to a runtime. Shell effects, such as opening a
URL or a terminal, go to the platform. The native runtime runs daemon
effects with tokio and `shoal-client`. The web client will run them over
Shoal's gateway.

## Screens

### The baseline

Current upstream [T3 Code](https://github.com/pingdotgg/t3code)'s UI is the
layout every shell starts from, without the parts the old Quay's web app
removed as unneeded. It is a reference for components and navigation; Quay
uses its layout, never its name, wordmark or logos. Code ported from it keeps
its MIT notice.

On a wide screen, Quay has three columns:

- the sidebar, of projects and their threads, each with its status;
- the thread: its timeline, the plan card, the requests that wait for the
  user, and the composer, under the branch and environment toolbar;
- the right panel, with the diff, files, previews and PRs.

A terminal drawer opens below the thread. A command palette and settings
open over everything.

### Shoal's terms

| T3 Code | Shoal |
|---|---|
| Project | A registered repository; the spaces of no repository form one more group |
| Thread | A space with its agent's session |
| Environment mode | The [mode](modes.md) a new space starts in, which decides whether it gets a worktree once a branch is named, as for `shoal start` |
| Branch | The branch of the space's worktree, and the workspace it builds on |
| Thread status | What most needs the user, else what the agent does |
| Timeline | The posts of the space's threads and the user's messages to its agent |
| Work log | The agent's tool calls, from its session |
| Plan card | The steps the agent reports with `shoal progress` |
| Pending approval | A Shoal approval request the user decides |
| User input request | A Shoal thread that waits for the user |
| Diff | The workspace's diff against its fork point |
| Files | The files attached to the space |
| Preview | The space's running server, web and simulator demos |
| PR panel | The PRs the space links, with their checks |
| Terminal drawer | The agent's terminal, attached as `shoal attach` does, and the space's terminal demos |

Quay treats every space alike, whether it has a worktree or not. A view
offers what a space has, such as a diff for a space with a worktree, rather
than asking its kind. The sidebar lists workspaces and chats together,
nests each space below its parent, and orders siblings by their latest
activity. A filter lists matching threads flat. A setting hides done
threads; the selected thread always shows. An issue proposal outlives the
space that made it, so the screen lists the requests the user decides whose
space is gone apart from any thread. It also lists Shoal's unread alerts to
the user, such as why a push the user approved failed. An alert opens the
space it is about, and the user marks one read, or all the screen lists.

A thread's status is the first that holds of: a pending approval the user
decides, a thread or agent waiting for the user, failure, a blocker, work
under way, a queued agent, completion, a ready-for-review mark, a stopped
agent. Otherwise it is idle.

A thread offers to interrupt the turn its agent works on, as `shoal interrupt`
does, and to resume an agent that stopped or failed to start,
as `shoal resume` of that space alone does. Either is a write, and the
thread offers neither while one is on its way. The daemon's acceptance
confirms it, since the agent's stage can change again before a subscription
reports the change. A resume leaves the commands that stopped with the agent
stopped. The daemon names them only in its answer, so a notice keeps each as
the `shoal run` command that runs it again, quoted for a shell as `shoal
resume` prints it, for the user to copy whole.

A thread, its row in the terminal's sidebar and the palette offer to remove
its space, as `shoal rm` does. The client first asks the daemon what the
removal takes, and shows that for the user to confirm: the spaces below it,
its unsaved work with the files Git lists, its holds, and whether `shoal
restore` brings each back. The removal names the unsaved work of that check,
so the daemon refuses to delete work that appeared since. A workspace that
another lifecycle operation holds is not offered for removal until that
operation ends. The removal goes on in the background once the daemon
accepts it, and a step that fails then reaches the user as an alert.

A thread that waits for the user takes an answer in text. Where its latest
post from the other side carries a [surface](coordination.md#surfaces) the
user has not answered, the question also offers the surface's actions that
take no values as picks, marks the one it recommends, and shows the rest of
the surface as text. A pick answers that post's surface by its action, as
`shoal send --action` does, so a surface posted since is never answered by
it. An action that takes values is answered from the command line.

A draft of a new thread asks the daemon what a start in its repository may
take, each time it opens, since the config can change between two drafts:
the modes the start dialogue offers, the usual one first, the agent a start
that names none runs, and the agents the client's search path holds. The
draft shows the mode and the agent it starts with and offers the others. It
takes a branch only where its mode opens a workspace on one. The start names
the mode and the agent the draft shows. A draft the daemon has not answered
names neither, and the daemon settles both as for `shoal start` without
`--mode` and `--agent`. While a draft that opens again waits for its answer
it keeps what the daemon offered it before, and an answer that fails takes
that back. A repository has one such question on its way at a time, so a
draft that opens during one waits for its answer and no answer arrives after
a later one's. Where a hub places the start, the default agent is the one of
the machine it chose.

An open issue or PR that no thread works, and no queued start names, offers
a thread that starts on it. The repository's draft then names the item and
starts without a task, which the item gives the agent, and without a branch,
which the item names. The draft asks the daemon what a start on that item
may take, since the item's labels can settle its mode, and offers a mode
only where the daemon leaves one open. Taking the item off the draft keeps
what the user wrote.

The timeline holds the agent's session too: what it was prompted with, what
it wrote, and its tool calls as the work log. The core follows the session
of the thread the main view shows, through the daemon's event follow, and no
other: a session's events are large, and a thread out of view needs only its
status. A space that goes on in another session shows that one.

A thread whose agent waits for its first launch has no session yet, so the
timeline stays empty and tells of no session it misses.

The follow starts at the last page of each of the session's files. The core
reads the page before what it holds of a file when the shell asks, and puts
its entries first: a long session costs what the user reads of it.

A message the user sent shows once. When a later prompt of the session
carries its text, the timeline shows the prompt, as the agent read it, and
leaves the message out.

The work log tells what a call did by the shape of its input, such as a
command, a file with the text to put in it, or a pattern to search for,
never by its tool's name. Each agent tool names its tools its own way, and
the shapes are few. Calls that only look at things, between two things the
agent said, show as one item. A call without a result runs until its turn
is over, which means its tool never answered: the agent is prompted again,
or it no longer runs, or its hook reports the turn as ended.

The core cuts what an item shows, such as a command's output to its first
and last lines, so every client shows the same. A client draws the lines it
gets and decides only how.

Each project lists its repository's open issues and PRs, each beside the
space that works it, a queued start of it and what blocks it, to start work
from. Quay subscribes to a repository's open items while the list shows, and
never reads the forge itself, as [open items](links.md#open-items) explains.

A demo on another machine names that machine's ports, so its preview opens
through a forward to this one, which [demos.md](demos.md) describes. The
native runtime starts the forward when the user opens the preview, never for
every listed demo: each forward holds a port, and a simulator demo's starts
its viewer. The core keeps one forward per demo of a space and shows where it
serves on the row; opening the preview again reuses it. A web demo, or a
simulator demo's viewer, then opens as a page. A server demo's row shows its
address here, which no browser opens. A listing of the
space without the demo stops its forward, and so does the runtime's end. The
web client cannot listen on a port, so its previews of other machines' demos
have no link.

### The terminal client

The terminal client draws a thread as a transcript, as terminal agent tools
do: the timeline, then the thread's status with the plan's current step,
then the pane the user types in. A request that waits for the user, an
approval, takes that pane's place until the user decides it or chooses to
write to the agent instead. The sidebar lists the threads beside it on a
wide terminal and over it on a narrow one.

A space's Shoal threads show apart from its agent's session, each in a tab
of its own under the title, so a long session never buries a question. A tab
marks a thread that waits for the user, and the pane answers in the thread
whose tab shows. A question's picks take the pane as an approval's options
do, until the user picks one or chooses to write an answer instead. A list
longer than the terminal has rows for shows the picks that end at the marked
one, between counts of those before and after. A terminal too short even for
that keeps the marked pick in view, at the cost of the pane's last lines. The
field that answers a question shows under what its surface notes.

A thread opens at the end of its agent's session. Scrolling up from the
top of what the timeline holds reads the page before.

The keys work as in vi. A thread opens in normal mode, where they scroll,
switch tabs and decide an approval, and a key enters insert mode, where
they type into the pane. The footer names the mode and the keys that act
in it.

The client asks the terminal for its background colour and makes its fills
from it: a block behind what the user writes, a panel behind the sidebar and
a code block, and a green or red tint behind a line a diff adds or removes.
It sets no background of its own, so it keeps the terminal's theme, and its
settings offer none. A terminal that does not tell its colour shows no
fills. There a code block is indented and coloured, and a diff's lines take
their colour alone.

A table's cells stand in columns under a ruled header. A table wider than
the view wraps each row instead.

While no thread shows, the main view names the keys that lead to one. The
draft of a new thread is written at the bottom, where a thread is written
to: the task over the branch, the mode and the agent, in one block. Tab
goes around them, and the keys that move left and right choose a mode or an
agent.

In a thread, `s` interrupts the agent's turn and `r` resumes a stopped
agent, in normal mode only. The footer names the key while it applies. `D`
asks to remove the thread, there and on its row in the sidebar, and only an
unmodified `y` confirms the removal it then shows. What the removal takes
scrolls where the terminal cuts it off, and `y` confirms once its end has
shown.

The right panel shows in the thread's place, under the same title: the
diff with each line's number, the files, the previews and the PRs, which
open from the cursor. A draft and a project's items show without it, and
it shows again with the next thread.

A project's open issues and PRs show in the main view, from the project's
row. A row goes to the thread that works the item, or opens it on the forge.
`s` drafts a thread that starts on the row's item. The draft names the item
where its branch would show, and tab reaches it there, where `x` takes it
off the draft.

The settings show over the view. The client keeps them for its run only:
it has nowhere to store them yet. The newest of the user's unread alerts
shows on a line above the view, with how many more wait. A key shows them
all over the view, where they are read, opened and marked read.

A request that outlives its space has no thread to show in. A line above
the view tells of it, and it is decided over the view.

A notice shows above the view too. One that keeps what the user wrote shows
its first lines, and a key copies it whole through the terminal's
clipboard, which not every terminal offers a program.

The client has no drawer. It lends its terminal to the one the user opens,
the agent's through `shoal attach`, and takes it back when the user detaches
or it ends. It hands a URL to the desktop's opener.

What only this client holds, such as which pane has the keys, its mode, how
far a timeline is scrolled and where a cursor stands, lives in the client
and never reaches the core.

### The web client

The web client lays the three columns out as T3 Code does. On a narrow
screen, such as a phone's, the thread fills the screen, the sidebar slides
over it and the right panel covers it.

A space's threads show in tabs over the timeline. The session's tab also
lists each question that waits, as a link to its thread's tab.

A draft offers its mode and its agent in menus beside the branch. A row of
a project's issues and PRs offers a thread that starts on its item. The
draft names that item in the branch's place, beside a button that takes it
off the draft.

The timeline stays at its end while the user reads there: when something
arrives, and when the window or what shows below the timeline resizes it. A
session with nothing in it says what it waits for. A notice shows below the
top bar, clear of the field the user types in. Escape closes what lies over
the page, the palette or the settings. The question before a removal is a
modal dialog: the keyboard stays within it, starting on the button that
keeps the thread, and Escape keeps the thread too.

Leptos draws from the core's screen, which the client reads again after each
message. A part of the page redraws only when what it shows changed, so a
field keeps its focus and a timeline its place while the user types.

What an agent wrote, in its session or in a thread, shows as Markdown.
What the user wrote shows as they typed it, as in the terminal client. An
agent's output is not trusted: the client shows HTML in it as text, loads
no image it names and opens only web and mail links.

The web client reaches no Shoal yet. Until the gateway exists, it answers
the core's daemon effects from sample records and refuses every write. A
draft there offers the modes and agents of a default config. It draws no
terminal and keeps no replica.

## Toolkits

| Client | Toolkit | Terminal |
|---|---|---|
| macOS, iOS, iPadOS | SwiftUI, through UniFFI bindings to the core | Ghostty (GhosttyKit or libghostty) |
| Linux desktop | iced with libcosmic | libghostty-vt in an iced widget |
| Terminal | ratatui | none: it runs in the user's terminal |
| Web | Leptos, over the core compiled to wasm32 | ghostty-web |

- **Native behaviour.** Each platform gets its native toolkit. SwiftUI
  follows Apple's conventions on the Mac, iPhone and iPad, and iced with
  libcosmic follows COSMIC's on Linux. A shared web UI would behave the same
  everywhere and native nowhere.
- **Thin shells.** The view models keep four shells cheap.
- **Ghostty everywhere.** One terminal engine runs on every platform.
- **The web client** runs in any browser and reaches Shoal through the
  gateway. A static host serves its files. It has the lowest priority.

## Cache

### The UI never waits on the network

Every client renders from its in-memory model. Input reaches the screen
within one frame.

A write shows in the model at once, as pending: a message in the timeline, a
decision on its request, a new name, a new thread in the sidebar, an alert
gone from the unread ones. It is confirmed once the daemon accepts it and a
subscription brings its change, such as the user's post in the thread or the
space a start created. Neither confirms alone: a change can arrive before
the daemon refuses the write.

The daemon's acceptance alone confirms a write whose change a later one can
hide from every subscription:

- a message to an agent, whose alert the agent can read before any
  subscription reports it;
- a rename, which another client can follow with its own before any update
  shows it;
- an interrupt or a resume, whose agent can start its next turn or fail to
  start before any update shows it;
- a removal, which goes on after the daemon accepts it and can fail without
  the space ever leaving;
- a decision whose approved work the daemon started, such as a push, whose
  request stays pending while the work runs and again if it fails.

A later rename of a space replaces a pending one.

When the daemon refuses a write, it rolls back with the daemon's reason.
What the user typed returns to where it came from, ahead of anything typed
there since; a refused start returns to its repository's draft, with the
branch its mode left out. A draft the user has since begun on something
else, another item or a task of its own, stays as it is: the notice then
names what the refused start was on and keeps its task. Text whose
place goes, before or after the refusal, such as an answer to a thread
another client resolved, moves to a notice. On a
healthy link, a confirmation arrives within a few hundred milliseconds.

### Replicas

One replica per machine lives in the daemon. The hub and every daemon
replicate every machine's records, and subscriptions serve them from the
replica. Every local client and the CLI read that one copy. The replica never
routes a request, and writes never touch it.

A client keeps the records its subscriptions report by source and key. One
source's snapshot or removal never drops another source's copy of a record,
and views show a reachable source's copy, else the first source's. When a source cannot be reached, its
records stay and show as stale, with the time they were last current. Its
next snapshot replaces them.

A client without a daemon, such as the iOS app or a browser, keeps its own
replica in a store behind the core's storage trait: SQLite on iOS and iPadOS,
IndexedDB in the browser. Each change reaches the store as one batch, which
it writes whole. The store's futures need no runtime of their own, so either
runtime drives them. The core has an in-memory store; the others come with
their clients.

Session bytes, diffs, attached files and logs from other machines are cached
by keys that never go stale. Sessions load from their end and from offsets.

## Crates

Quay's crates depend only on `shoal-client`, `shoal-protocol`, `shoal-ids`,
the session parser and each other, as an outside app would.
`scripts/crate_dependencies.toml` enforces this. What Quay needs of Shoal
goes into those crates: the protocol, for example, re-exports the forge
types its records carry.

- **The core** (`quay-core`) holds the model, messages, `update`, the view
  models, the pending writes and the storage trait. It reads the protocol's
  types and never connects. CI builds it for wasm32.
- **The native runtime** (`quay-native`) runs the core's daemon effects
  against the local daemon, and drives a client's loop. The terminal client,
  the Linux app and the UniFFI layer of the Apple apps use it.
- **The web client** (`quay-web`) is the Leptos shell. Trunk builds it into
  the static bundle: `trunk serve` in its directory serves the page.
- **The session parser** (`agent-sessions`) turns agent session bytes into
  events, which the daemon runs and whose event types the protocol carries.
  It is pure, incremental and builds for wasm32. It depends on no Quay
  crate.
- **Shoal's gateway** knows nothing of Quay, and Quay runs none of its own.
- **One `quay` binary** runs the terminal client. The Apple and Linux apps
  ship as app bundles. `quay` ships with Shoal's version and tag, as its own
  Homebrew formula in the same tap.

The terminal client and the `quay` binary that runs it are built, and
releases attach the binary. The Homebrew formula and the other clients are
decided and not yet built.
