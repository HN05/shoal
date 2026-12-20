# Attached files

This file says what the `files` commands do.

```sh
shoal files [space]          # Pick among a workspace's or chat's files, or list them
shoal files [space] --print  # List them on a terminal too
shoal files [space] --path   # Only the paths of this machine's copies
shoal done --attach report.md    # Hand back a file with the completion
shoal files cp <space> [FILE...] [--id ID]... [--dir DIR] [--force]  # Write copies you own
shoal files add notes.md [--space S]      # Attach files without a message
shoal files add 'chart.html#Latency by region'  # Attach a file with a title
shoal files add --from <space> [FILE...] [--id ID]... [--space S]  # Attach another space's files
shoal files rm [FILE...] [--space S]      # Delete a space's files, or those with these names
shoal files rm --all                      # Delete the files of every idle workspace and removed space
```

## Spaces and copies

A space's attached files belong to a workspace or a [chat](chats.md), here or
on another joined machine. Shoal keeps a copy of each in the repository
directory's `.attachments`. A chat without a repository keeps them in the
`root_dir` it started in. A file of another machine's space stays on that
machine.

The commands name a space by its number or ID, and a removed space by its ID.
Run from a chat's agent outside any workspace, `shoal files`, `add` and `rm`
act on its chat.

## Pick a file

On a terminal, `shoal files` opens a picker over the space's files, with a
`+ Add file` row. Its keys act on the selected file:

- Enter prints a text file.
- Ctrl-Y prints the path of this machine's copy.
- Ctrl-O opens it in the application the desktop chooses and prints its path.
- Ctrl-D deletes its copy, as `rm` does.
- Ctrl-A, or Enter on the add row, asks for a file to add.

Workspace processes cannot open files.

Ctrl-Y and Ctrl-O first fetch a file another machine keeps. The fetched copy goes into
`.fetched` beside the workspaces of its repository, or into `root_dir` where
this machine lacks the repository. A later fetch of the same file replaces it.
A fetched copy stays for the
[retention period](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#cleanup)
after its fetch or last change, and goes with its repository.

## List files

`shoal files` lists the files instead of picking with `-p`/`--print`, `--json`
or `--path`, and when its output is not a terminal. Each row shows the file's
name, title, size, source, when it came and where its copy is: a path on this
machine, or the machine that keeps it.

The source says how the file came:

- `message`: sent down with `shoal send --attach`.
- `alert`: sent up with `shoal send --attach`.
- `thread`: sent with a post in a [thread](threads.md).
- `added`: attached with `shoal files add`.
- `result`: handed back with [`shoal done --attach`](completion.md).
- `handoff`: a copy of an agent's session that a
  [handoff to another tool](chats.md#hand-a-space-to-another-agent-tool) made.
- `pasted`: an image pasted into an agent through an
  [attach from another machine](network.md#paste-images-through-an-attach).

`--path` lists only the paths of this machine's copies, one per file. It
first fetches each file another machine keeps, as Ctrl-O does, and lists the
fetched copy. A file it cannot fetch, such as one on an offline machine, fails
the command with an error that names the file. With `--json`, it gives each
record with the `path` it lists.

`--json` gives each file as a record:

- `space` names the space it is attached to: its `id`, and its `name` when
  the file was attached, or its last once removed.
- `source`, `bytes`, and `title` when the file has one.
- `path`, or `machine` for a copy another machine keeps.
- `expires_at` for a removed space's file.
- `attached_by` is `{"kind": "user"}` for a file attached from outside any
  agent. A file an agent attached gives `{"kind": "agent"}` with its name as
  `agent`, its `execution` and, once the agent has reported it, its `session`,
  a workspace's agent or a chat's.
- `session` describes a handoff's copy: the `agent`, `session` and
  `integration` it copies, the `file`'s path in that tool's session
  directory, and in `transcript` whether that file is the conversation itself.

## Copy files

`shoal files cp <space>` writes copies of a space's files that the caller
owns, into the current directory or the one `--dir` names, each under its
name. `FILE` selects the files of that name, and `--id` the file of that
record number, which `--json` lists as `id`; without either, it copies every
file of the space. It reads each file from the machine that keeps it. It
prints each copy's path.

With `--id` alone, `cp` reads each record by itself rather than listing the
space. So a reader of a thread copies a file posted there, which it may read,
from a space whose files it may not list.

It writes nothing when a copy would replace a file that exists, unless
`--force` is given, or when two of the files share a name.

## Attach files

Every way of attaching takes a file as `PATH` or `PATH#TITLE`, split at the
first `#`. The title says what the file is, in one line of at most 128
characters. Clients show the name of a file without one.

`shoal files add` copies files of at most 100 MiB into the space's files. It
tells none of the space's agents. Adding the same file again keeps its copy,
and keeps its title unless the new call gives one.

The files are on the caller's machine, and the space may run on another
machine of the network. Then the caller's machine sends each file there,
which keeps the copy. A file of the same name and contents keeps one copy.

`shoal files add --from <space>` attaches copies of another space's files
instead, with their titles, wherever each space runs. `FILE` and `--id`
select files as `cp`'s do; without either, it adds every file of that space. The copies list as
`added`, kept on the machine of the space that takes them. The caller must
reach both spaces.

## Delete files

`shoal files rm` deletes a space's copies before their retention ends: all of
them, or only the copies of the named files. It asks first while an agent or
command runs in the workspace, or while the chat runs.

`--all` deletes the files of every workspace and chat where nothing runs, and
of every removed space. It asks first; noninteractive and JSON calls confirm
with `--yes`.

Sending a file again makes a new copy of a deleted one.

## Retention

A space's files outlive it. They stay for the
[retention period](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#cleanup)
after its removal, as its [checkpoints](removal.md#checkpoints)
do. Until then, `shoal files <id>` lists them with when they go, and `rm`
deletes them. Both work on another joined machine too, since the hub knows
where each removed space's files are. `shoal restore` gives the files back to
the space it reopens.

When space runs low, [disk space](load.md#disk-cleanup) cleanup may delete a removed
space's files, and fetched copies nobody changed since their fetch, before
their retention ends.

## Scope

Scoped agents list and copy the files of every space they read, workspace or
chat, as their
[`read_any_space`](modes.md#permitted-actions) permission allows, and a
removed space's files where they read the space it was below. They read a file
posted in a thread they read, wherever it is kept.

They add and delete the files of their own space, of the spaces below it and of
the removed spaces that were below one of those. `files add --from` reads its
source and adds to a space they control. They cannot use `--all`.
