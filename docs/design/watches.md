# Saved watches

`shoal-watches` keeps what each space follows, what each watch last saw and
the changes the space has yet to hear of. The [resolver](cli.md#selectors)
reads what a path reaches, and [alerts](coordination.md) carry the changes.
See [saved watches](../reference/links.md#saved-watches) for the commands.

A saved watch belongs to a space, or to the user at space 0. Its agent can
be replaced, asleep or stopped, and the daemon can restart, without the
watch missing anything. Watching gives no control of what it follows.

## What a watch follows

Resolve every number to an identity before saving. A path that starts from
an entity follows that entity to its next number, and ends once the entity
is gone, even when another takes its number. While the hub cannot say where
an entity is, or a space is on its way to another machine, the watch waits
and reads nothing by the old number.

A set is a query, read anew at each look. It may be empty when saved. An
entity tells the same whether a path names it or a set reaches it, since
both compare the same facts and read the same history.

## A look

Each space's watches are read together, after a commit and at the pace of
`view --live`. Overlapping watches see one read of each entity. A look reads
without holding the store, then records its positions and changes and queues
the alert in one transaction. It records nothing when the space was done or
a watch changed meanwhile, since the next look reads what is recorded then.

The first look of a watch records what it finds and tells nothing. What that
look could not read of an entity starts as silently once a later one reads
it. Later looks tell of three kinds of change:

- An entity came to the path or left it. A source that does not answer
  removes nothing.
- A fact changed: a selected field, or what the entity's status line says.
  Leave out what changes all the time, and how values are formatted.
- Something happened, though the facts may read the same afterwards. A
  space's log, a thread's posts and an item's activity tell of it. Keep a
  position in each and tell every entry once. A fact that the history tells
  too is told by the history alone, once the watch has a position in it.

A position must not start past a change that the first facts lack. Take the
position in the local log before reading anything. Activity on a forge and
logs of other machines can only be read after the facts, so the next look
still compares the facts and may name a change that the history tells too.

## Alerts that would cause alerts

An alert of a watch starts a turn of the space's agent. If a watch told of
that turn, the space would wake itself, or two spaces each other, without
end. So a watch of a space, unlike one of the user, tells of no turn that a
watch can start:

- It leaves out the space it belongs to. Saving a watch of that space alone
  is refused.
- A path that follows turns, such as `s:idle` or `s/state`, leaves out every
  space that has saved watches. One that was a member stays, silently, until
  it has none.
- A watch of such a space whole leaves out how its turns end: that it needs
  input, is ready or failed, or that its agent exited.
- Saving is refused for what every turn changes: a machine's free memory,
  agents, usage and queue, and paths that go on from spaces picked by turns,
  such as `s:idle/pr`. A condition such as `m[memory/free<10GiB]` changes
  rarely enough.

Every watch leaves out the alerts that watches send, and the log entries that
an alert itself causes, such as an agent waking. Progress and blockers are
told, since an agent sets them on purpose. A machine reports to the hub which
of its spaces have watches.

## Telling a space

Changes wait in the store until the space has read the alert that tells of
them. One unread alert at a time tells of everything that waits, so a busy
watch fills no inbox. An alert the space cannot take keeps its changes
waiting. The user's alerts count as read once recorded.

Decide whether the space may still read an entity after everything else is
read, for new changes and those that waited. Tell only the number of the
entities it may no longer read. A change waits while access cannot be
decided. The nearest space above a removed space that remains decides who
reads its changes, as for its log.

At most 500 changes wait. The next alert says how many older ones went.

## Done and undone

`done` suspends the space's watches in its own transaction. It takes back an
unread alert and returns its changes to those that wait. Nothing reads or
wakes for a space that is done.

After `done --undo`, the next look reads on from the saved positions. One
alert tells of what waited and what the watches missed, including activity
that came and went where Shoal still has its history. Otherwise it says that
Shoal may have missed changes and shows what is known now. That happens when:

- a log dropped entries since the position, or its space runs on another
  machine now, which numbers its own log,
- a forge gives an item only as it is now.

A watch that cannot be read then catches up once it can, and holds back no
other. If the space is done again first, its catch-up starts over.

`unwatch` drops a watch with its positions and its waiting changes.

The [model](../../crates/shoal-watches/specs/saved_watches.qnt) checks that
nothing is told twice, forgotten or told while the space is done, across
restarts, repeated completions, removals, restores and lost access. Its
traces replay against the store.

## Removed and moved

A removal suspends the space's watches as `done` does and keeps them beside
its removal record. They go when the record expires. A restore gives them back
once the space has its links again, which its watches may read, and the space
catches up in one alert. The next start of the daemon finishes a restore that
was cut short.

A package takes them to another machine. Machines number their own
repositories, so the package names the origin of each repository that a path
starts from, and the watch follows the repository registered there with that
origin. Without one, the watch ends and says so, as does a watch of an alert,
which only its own machine has. A copy gets no watches, since the original
keeps watching.
