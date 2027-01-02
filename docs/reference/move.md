# Moving spaces

A move stops the original agents and transfers their sessions. **Use
`--keep` for a [copy](#copies)** if you want to keep working here.
Use the same Shoal version at both ends.

## Choose a destination

| Destination | Example | Children by default |
| --- | --- | --- |
| [Joined machine](#move-to-a-joined-machine) | `shoal move s7 --machine server` | Stay linked across machines |
| [SSH host](#move-over-ssh) | `shoal move s7 --ssh other` | Move too |
| [File](#write-to-a-file) | `shoal move s7 -o topic.shoal` | Move too |

Override the default with [`--recursive` or `--no-recursive`](#spaces-that-stay).
On a terminal, omit the destination to choose interactively. Scripts
must specify one. Use `--no-resume` with SSH or a joined machine to leave
agents stopped until `shoal resume`.

```sh
shoal move s7 --keep -o copy.shoal
shoal restore --from copy.shoal
```

For a batch, name several spaces or use `--repo app --all`. Give a
[directory](#several-spaces) for file output.

## How a move runs

The daemon runs the move, so the move finishes even after the terminal that
started it closes.

The daemon checks the spaces before it ends any. A move that would end spaces
besides those named ends nothing at first. The command asks, unless given
`--yes`, listing each space with its kind and agent. It then starts the move
again for what the user agreed to.

The command follows the move and prints a line for each space as it goes. With
`--json`, it prints what the move did with each space, under `moved` and
`failed`. An interrupt cancels the move before its next space. A second
interrupt stops following and leaves the move running.

### A move that lost its worker

If a worker exits or the daemon restarts, wait for the alert with each
space's outcome. A second move fails with `move_in_progress` meanwhile.

- Before delivery, Shoal can retry packing. If the reader of `-o -`
  never received the package, Shoal can queue local restores.
- After confirmed delivery, Shoal finishes removal at the source.
- If delivery is uncertain, agents stay stopped. Joined machines
  [check the claim](#the-claim). For [SSH](#when-it-fails) or a pipe,
  check the destination before resuming or removing anything here.

## What a move takes

Each package contains removal records, agent sessions, attached files, threads
and a checkpoint for each workspace. Included children follow their parents.
Readers stay behind and lose access. Shoal omits commits already on the default
remote's default branch from the Git bundle.

Ignored files, leases, permits, approvals, grants and holds stay behind. Setup
rebuilds what the workspace needs.

### Attached files

A moved space keeps its [attached files](files.md). `shoal files s80` lists
them where it arrives, and `--path` and `cp` read the copies there. Files that
other spaces sent with posts in the [threads that move](#threads) go along and
become the moved space's.

Before a move stops any agent, it checks that it can read each attached file of
the space. When it cannot, it names each such file with the `shoal files rm`
command that deletes it, and refuses. Make the file readable or delete it, then
retry. A thread's file from another space that Shoal cannot read stays behind
with a warning. So does any unreadable file of a removed space.

While the move runs, adding or deleting the space's files is refused with
`move_in_progress`. The source keeps its copies for the
[retention period](files.md#retention) after the move, since alerts and threads
there can still name them. When the space comes back within that time, those
files are attached again, including any deleted on the other machine.

A copy takes no attached files.

### Threads

The threads numbered in a moved space go with it, open or resolved, with their
posts and the files sent with them, under the same selectors, such as `s80/t1`.
Its agent posts in them and resolves them where it arrives, and the other side
keeps them under those selectors. A new thread there takes a number none of
them holds. While the move runs, new threads, posts, resolutions, forwards and
other requests that change them are refused with `move_in_progress`. Retry once
the move ends. When another space in them finishes, is removed or comes back
meanwhile, they close or reopen where they arrive, as long as both machines
share a hub.

Some parts of those threads stay behind:

- The numbers other spaces gave those threads. Those spaces reach them under
  the moved space's selector.
- Spaces linked to them.
- Edits made for them.
- The reviews their findings came from, and settlements proposed for those
  findings.
- Comments of a review not yet sent.
- Between machines that share no hub, what the source did to them after it
  packed them, such as closing them when another space there was removed.

The threads of spaces that stay, which the moved space opened, holds or took
part in, stay open where they are, with the moved space as a party on another
machine. It reaches them under their own selectors, such as `s5/t3`. Any number
it gave them goes.

A copy takes no threads.

A space whose agent reported no session moves with a warning. Its agent starts
as a new one where the space arrives.

### Queued agents

A space whose agent waits in the queue to start takes its launch along, with
its priority and the issues, PRs and CI runs it waits for. The agent waits
there for its space's preparation and those blockers, unless `--no-resume`
leaves it for `shoal resume`.

A launch that waits for a space or a queued agent goes as a `failed`
entry. When `shoal resume` queues the launch, it waits again for spaces
the destination can still find. A queue entry without a space ID stays
local to its machine.

A move, other than a copy, is refused before it stops anything when an
agent queued here waits for a space it takes or the agent queued there. The
refusal names each wait. Move the spaces once those agents have started, or
cancel their launches with `shoal queue cancel`. While a move is under way,
a new wait for a space it takes is refused.

### Spaces that stay

`--no-recursive` leaves the spaces below here, with any destination.
`--recursive` takes them, the default except with `--machine`. A space below
that is named too goes in the package that carries the space above it.

Each space that stays keeps running, with the spaces below it. On a move to a
joined machine, it stays below the moved space. Otherwise it moves up one level,
below the moved space's parent, or to the top level when that parent cannot
take it.

A workspace that stays keeps its branch and the branch it builds on, which the
removal keeps. It loses only its link to the moved workspace. Requests that the
moved spaces decided for the spaces that stay pass to the nearest space above
them with an agent, or to the user.

## Write to a file

Use a new file. Shoal saves sessions and removes the space once it has
written the package. With `-o -`, removal follows the write to standard
output. **A successful write to a pipe does not confirm an import.**
Use [`--ssh`](#move-over-ssh) to wait for the remote result.

The export refuses, before it ends anything:

- when the file exists,
- when the daemon cannot create a file in its directory within 30 seconds,
- when `-o -` would stream from a place that closes with the space.

It also refuses, listing each failing space, when a space it takes:

- is [disposable](removal.md#disposable-spaces), whose removal keeps no
  record to package,
- is a workspace whose uncommitted files a checkpoint cannot keep,
- is held by another lifecycle operation,
- holds the file,
- is, for `-o -`, one the terminal closes with or the space the command runs
  in.

A workspace whose HEAD or unsaved files changed after its file was written
stays here too. The report says so and names the `shoal rm` that removes it
here.

### Several spaces

`-o` names a directory for several spaces:

- `shoal move <space>... -o <directory>`, or the spaces a picker selects when
  `-o` names an existing directory;
- `shoal move --repo <repository> --all -o <directory>`, for every workspace of
  the repository, and every running space without a worktree.

The move writes each space to `<id>.shoal` in the directory, which it creates
when missing. A file is named after the space's ID, since names repeat. A space
below another selected space goes in that space's file. So the directory gets a
file for each space that no other selected space carries.

The move checks every space as a single export does. It also checks that no
workspace is in another lifecycle operation. When one space cannot be exported,
it lists each refusal and ends nothing. It asks once before ending the spaces,
then exports each one and lists the files it wrote. A failure there leaves the
other spaces to export. The command then exits 1 and names each failed space.

### Removed spaces

A space already removed, as by cleanup, exports from its removal record. The
export takes the records of the spaces its removal took. Every record stays
here, and nothing is removed again. Each refusal that still applies to a
removed space holds.

With `--no-recursive`, a removed space exports with its own record only. The
records of the spaces its removal took stay here, and restoring one opens it at
the top level.

### Spaces on another joined machine

A space another joined machine runs, or whose removal record it keeps, exports
to a file here too. That machine packs the space and keeps the package until
this machine's daemon has read it through the hub and written the file or the
command's standard output. That machine then ends the space, or for `--keep`
deletes the copy's package. It also deletes a package that no machine reads
within 30 minutes. A removed space's record stays on that machine.

With several spaces, each machine's spaces go after this machine's. With spaces
of more than one machine, each other machine first checks its own without
ending any. The one question lists what each machine would end.

## Copies

`--keep` leaves the spaces and the spaces below them running, and moves copies
of them instead. A copy is:

- for a workspace, a new checkpoint, as `shoal checkpoint` takes one;
- for the named workspace with `--checkpoint N`, an earlier checkpoint, as
  `shoal restore <workspace> --checkpoint` lists them;
- for a space without a worktree, a copy with its session.

`--keep` refuses a removed space. `--checkpoint` takes one space only.

With several spaces, a directory or `--all`, `--keep -o` writes a copy of each
space that no other selected space carries to `<id>.shoal` in the directory. It
reports each space it cannot copy and copies the rest.

### Opening a copy

A copy opens under an ID of its own, below the copy of the space it was below.

A workspace copy opens as a new workspace on the nearest free `-2`, `-3`, ...
variant of its branch. It links to the original's issues, but not its PRs or CI
runs. A workspace copy that builds on its parent's branch builds on the copy's
branch.

A copy of a space without a worktree opens as a new space.

`shoal resume` starts a copy's agents from forks of their sessions, as
[`shoal start --fork`](create.md#fork-the-parents-agent) does. An agent without
a session starts as a new agent, told the space is a copy. Forks get session IDs
of their own, so the original conversations never change.

A copy of an earlier checkpoint warns at export and at import that the agents'
conversations describe work its files lack. Its agents are told so too.

`restore --from` refuses `--keep-sessions` for a copy.

## Move to a joined machine

Choose an online destination by number, name or ID from `shoal network ls`.
Run the command on any joined machine. For example, to bring a remote
space here, run `shoal move s7 --machine`. The machine that owns the
space runs the move. Source and destination must be distinct and online.

The space keeps its ID and number. The destination
[imports the package](#import-a-package), cloning a missing repository
if needed, and tells resuming agents where they are.

### Attaches during a move

`shoal attach` waits for the move and follows the space to its new
machine. If the move fails and Shoal queues a local restore, the attach
can bring the agent back here. If no joined machine runs the space
within 30 seconds of departure, the message tells you how to attach at
the destination.

### The claim

The destination's claim of the space at the hub commits the move:

- When the destination took none of the package, the spaces stay here, and
  their agents' restores are queued.
- Once its claim stands, the spaces are the destination's and end here. That
  holds when setting them up there fails too. The move reports the failure, and
  `shoal restore <id>` retries it there.

When the destination cannot say how its import went, as when the link drops,
the move asks the hub whether it claimed the space. While the hub cannot be
asked, the agents stay stopped here and the move asks again every 30 seconds.
Once the hub answers, a machine that did not claim the space no longer can.
When the destination's claim got no answer, it keeps the space's record, and
`shoal restore <id>` there claims the space again before it opens it.

`--keep` copies the spaces there as new spaces, without a claim.

### Removed spaces

A removed space's record moves to the joined machine too. That machine records
the space as removed under its ID and claims it at the hub, so
`shoal restore <id>` opens it there. This machine forgets the record once the
claim stands. It keeps the record when the claim is refused. When the
destination could not report the arrival, `shoal restore <id>` here asks the
hub first, and opens the space only once the hub says it stayed here.

### Agents moving spaces

A space's agent moves every space its scope reaches to a joined machine,
with no permission key. It does so from another joined machine too. It moves
the record of a removed space it may restore. A copy of its own space, which
opens beside it, takes its `admin` permission.

A move that would stop the agent asking for it, as of its own space or a space
above it, starts once that agent's turn ends. The agent then
continues on the other machine from its session. A move that leaves the space
here tells the agent why.

## Move over SSH

The source daemon runs SSH in batch mode. Configure the host alias and
a key that works without prompting **on the source machine**. Only the
user can move another joined machine's space over SSH. Use `--shoal <path>`
if the remote shell cannot find Shoal.

Shoal checks that `ssh <host> shoal repo ls` works before stopping agents.
It checks the [batch](#several-spaces), asks once for consent and sends
each package to `shoal --json restore --from -`. It removes the original
only after a successful import.

### When it fails

When the export fails, `ssh` cannot run, or the import fails with
`not_imported`, the space stays here. Its stopped agents' restores are queued,
and the report gives the other machine's error.

When the import fails otherwise, as when setup there fails or the connection
drops, the space stays here with its agents stopped, since the other machine
may have it. The report names the `shoal rm` that removes the space here once it
arrived there, and the `shoal resume` that continues it here otherwise.

A workspace with a space below it that stayed is not exported and stays here.

The import can succeed while the space cannot end here. A workspace's HEAD or
unsaved files may have changed since its export, its own `hooks.pre_remove`
included, or its `hooks.pre_remove` may fail. The space then stays here too. The
report says it now exists on both machines and names the `shoal rm` that removes
it here.

### Copies over SSH

`--keep`, with `--checkpoint N` for one workspace, copies the spaces as
[`--keep -o`](#copies) does. It imports each copy there as a new space and
leaves the space running here. It asks nothing. It reports a space it cannot
copy or import there, and copies the rest.

## Import a package

`shoal restore --from <file>` hands a package to the daemon. `-` reads standard
input, which must not be a terminal. The daemon reads the package whole and
refuses one that another Shoal version wrote.

### Where a space goes

Use `shoal restore --from topic.shoal --parent s3` to open the package's top
space below space 3, or `--parent 0` to open it at the top level. The choice
applies to each package. The spaces below keep their parents from the
package. Without `--parent`, the top space keeps its recorded parent when
that parent can take it. Otherwise it opens at the top level.

The [parent checks](removal.md#restore-a-removed-space) run on the importing
machine. To choose a parent over SSH, pass the option to the remote command.

```sh
shoal move s7 -o - --yes | ssh other shoal restore --from - --parent s3
```

The import continues the package's space:

- in the registered repository with the exported repository's origin,
- or in the repository `--repo` names,
- or, for a space without a repository, in `root_dir`.

A space the package carries goes to the repository with its own origin. When it
is of the package's repository, it goes where the package's space goes.

When no registered repository has an origin the import needs, the import
registers that origin as a clone, as `shoal start <url>` does.

### Several packages

`--from` takes several files, or a directory, whose `.shoal` files it reads in
name order. The import continues each one and goes on after a failure. It lists
every space it continued. It exits 1 and names each file it could not import or
whose `hooks.post_setup` failed.

### How a space opens

The import records each space as removed, then restores it as
[`shoal restore`](removal.md#restore-a-removed-space) does, under its ID. A
workspace's record gets its checkpoint once the repository has the commit the
bundle builds on, fetching the default branch when it lacks it. When the
restore fails, `shoal restore <id>` retries it.

The spaces a package carries open after its space the same way: parents first,
each below its parent, and each workspace set up before the spaces below it. A
space that cannot open fails the import, which goes on with the rest and names
each failure. So `shoal move --ssh` keeps such a space here. Its record there,
where the import made one, stays for `shoal restore <id>`.

An imported space opens as `shoal restore` reopens a
[removed space](removal.md#restore-a-space-without-a-worktree): in its
repository's checkout, or in `root_dir` without a repository.

The import queues the restores of the agents the export stopped, as
`shoal restore` does, under the importing machine's agent limits. With
`--no-resume`, the agents of every imported space stay stopped, and the report
names the `shoal resume` that resumes them.

### Sessions

The package carries the files of each session the agents reported, such as
Claude Code's and Codex's transcripts. The import puts them where the agent
looks for them. It keeps a file already there unless the imported one continues
it. So a session continues by its ID on any machine.

The export leaves out a session whose files it could not read, with a warning.
That session continues only on the machine that exported it. `--keep-sessions`
keeps every session, such as one whose files were copied by hand.
`--new-sessions` keeps none.

The session files stay with the removal record until the restore that opens the
space puts them in place, as the space's own configuration describes its
agents. They wait in the repository directory's `.sessions`, or in `root_dir`'s
for a space without a repository. An export of that record carries them again.
Files the restore cannot put in place, as in a development build without
`SHOAL_DEV_USER_FILES`, stay for the space's next removal record.

Every reopen, by import or `shoal resume`, trusts the workspace's path for the
agents that resume there. `shoal resume` starts an agent without a kept session
as `shoal start --in` starts a new one, instead of running its
`resume_command`. The agent is told the workspace moved.

### Refusals

An import is refused, before it records anything, when a space with the ID of
the package's space, or of a space it carries, is already here. `shoal rm`
removes that space here. Or `shoal move --keep` where the package was written
writes a copy, which opens under an ID of its own.

An import that fails before it records anything of the space, such as one whose
clone fails or whose package ends early, reports the error code `not_imported`.

## Who moves spaces

A scoped process moves a space to a file or over SSH, and imports a package, as
its space's `admin` [permission](modes.md#permitted-actions) allows. It moves only the
spaces its scope reaches. It imports only into its own repository, so its import
clones none. A move to a joined machine follows
[its own rule](#agents-moving-spaces). `shoal move` refuses a
[master session](workspaces.md#spaces-without-a-repository).
