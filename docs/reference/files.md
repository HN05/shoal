# Attached files

Use `shoal files` for a space's attachments. For a permanent copy, use `cp`.
Paths printed by `--path` point to Shoal-managed files subject to
[cleanup](#retention).

```sh
shoal files add 'report.md#Test results'
shoal files s12 --print
shoal files s12 --path
shoal files cp s12 report.md
shoal files add --from s12 --id 37
```

Replace `s12` with the source space and `37` with a record ID from
`shoal files s12 --json`. To deliver a result on completion, use
[`shoal done --attach report.md`](completion.md).

## Spaces and copies

Use a space number or ID for a live space and the permanent ID after
removal. From an agent without a worktree, listing, adding and deleting
default to that space.

The space's machine keeps the attachment in the repository directory's
`.attachments`. A space without a repository uses its original `root_dir`.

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
  [handoff to another tool](modes.md#hand-the-work-to-another-tool) made.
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
  a space's agent.
- `session` describes a handoff's copy: the `agent`, `session` and
  `integration` it copies, the `file`'s path in that tool's session
  directory, and in `transcript` whether that file is the conversation itself.

## Copy files

`shoal files cp s12` copies all files from space 12 to the current
directory and prints each path. Use `--dir DIR` for another destination.
The source can be on another joined machine.

- Give names to copy every matching file. Repeat `--id` to select
  individual records.
- For an attachment in a thread, use the record ID alone. This works
  even if you can read the thread but cannot list the space's files.
- Shoal checks destinations before writing. Use `--force` only to
  replace existing files. If two attachments share a name, copy them
  separately by ID into different directories.

## Attach files

Use `PATH` or `PATH#TITLE`. The first `#` starts a one-line title of
up to 128 characters. Without a title clients show the filename.

`shoal files add report.md --space s12` copies a file of at most
100 MiB to the destination machine without messaging its agent.
Adding the same name and content again reuses the copy and preserves
the title unless you supply a new one.

`shoal files add --from s12 --space s15` copies attachments between
spaces, preserving titles and recording the source as `added`. Select
files by name or ID as for [copying](#copy-files). Omitting both
selects every attachment. You need read access to the source and
control of the destination.

## Delete files

**Omitting filenames and `--id` deletes all attachments in the selected
space.** Check `shoal files s12 --print` first. To delete every copy named
`report.md`, use `shoal files rm --space s12 report.md`. To delete one of them,
give its record ID, as in `shoal files rm --space s12 --id 37`. Shoal asks for
confirmation while the space's agent or a command runs. Sending a deleted file
again creates a new copy.

`shoal files rm --all` reaches every idle space and every removed space. It
asks first. Noninteractive and JSON calls require `--yes`.

## Retention

A space's files outlive it. They stay for the
[retention period](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#cleanup)
after its removal, as its [checkpoints](removal.md#checkpoints)
do. Until then, `shoal files <id>` lists them with when they go, and `rm`
deletes them. Both work on another joined machine too, since the hub knows
where each removed space's files are. `shoal restore` gives the files back to
the space it reopens.

A [move](move.md#attached-files) takes a space's files along. The machine it
left keeps its copies for the same period.

When space runs low, [disk space](load.md#disk-cleanup) cleanup may delete a removed
space's files, and fetched copies nobody changed since their fetch, before
their retention ends.

## Scope

Scoped agents list and copy the files of every space they read, as their
[`read_any_space`](modes.md#permitted-actions) permission allows, and a removed
space's files where they read the space it was below. They read a file posted in
a thread they read, wherever it is kept.

They add and delete the files of their own space, of the spaces below it and of
the removed spaces that were below one of those. `files add --from` reads its
source and adds to a space they control. They cannot use `--all`.
