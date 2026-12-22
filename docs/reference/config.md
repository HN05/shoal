# Configuration

This file says what the commands that set up, show, edit and check Shoal's config do.
The [configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md)
describes the files, their layers and every option.

## Set up config

```sh
shoal start -m configure --prompt "Configure this machine's global config"
shoal start -m configure --prompt "Configure my-project"
```

An agent in the [`configure` mode](modes.md#the-configure-mode) writes config
with you, in a [chat without a repository](chats.md#master-session). Its task
names what it configures: this machine's global config, or a repository. The
agent studies how the machine or project is used and works out which settings
would help. It asks you about each setting before it writes it, and writes
only what you agree to. It reads the options from `shoal config reference`.

The agent writes the global config with `config set`, and a repository's local
config with `config set --repo`, which keep each file's comments and follow
its `admin` permission. `config set` creates a file that does not exist yet.
`--machine` starts the chat on the machine it configures, so that machine's
files change.

For a repository, the agent asks you in a [thread](threads.md) whether to
commit the config or save it locally. It skips the question when you have
said already. It also tells you about a committed or local config the
repository already has.

- **Commit**: the agent creates a child workspace on the `shoal-config`
  branch. It writes `.shoal.toml` there, or `.shoal/config.toml` when that
  file exists, with the scripts the config runs. It checks the config, tests
  the setup script with `shoal setup`, commits the files and opens a PR.
- **Save locally**: the agent writes the repository's
  [local config](#store-repository-config-outside-git), and the scripts it
  runs as executables in the `.shoal` directory that holds it. It tests the
  setup script with `shoal setup` in a throwaway child workspace, which its
  `shoal done` removes.

## Inspect effective configuration

```sh
shoal config show 3
shoal config show --repo my-project
```

`config show [workspace]` prints every effective repository setting and the
layer that set it, such as `shared config` for the shared file. A named table,
such as commands or ports, shows one entry per name.

For a mode's instructions and a rule's text, it shows the combined text, the
highest layer that configured it and the file that layer read. It warns about
each layer whose rule repeats the opening of a space's facts. The daemon alerts
about such a rule in the global config when it starts or reloads its config.

Without a workspace, it shows a scoped caller's own workspace's settings, else
those of the repository it acts in: a chat's, or that of the registered
checkout or worktree you are in. Otherwise it opens the workspace picker. `.`
names the workspace you are in.
`--repo NAME` shows a repository's settings in its registered checkout, and
`--repo r.` the current repository's.

`--json` returns `key`, `value` and `layer` for each entry, and `file` for a
template read from a file. Warnings identify skipped settings and explain
how to repair them.

## Check config files

```sh
shoal config check                  # The global and shared config, Rex's Lua files, and this space's repository config
shoal config check --repo my-project
shoal config check .shoal.toml
```

`config check` uses Shoal's strict parser and validators and reports every
file's error, naming the file and the key or line. It changes no file and
applies nothing. It exits 1 when a file or the combination has an error.

It checks the shared config alone and the global file over it. It checks
each repository file on its own, then the repository files over the global
files, which finds what only their combination breaks, such as a port range
that ends before the start another file sets. A file whose lower layer has an
error stays unchecked.

It also checks each [Lua file](terminals.md#rex-config) Shoal's Rex server
loads with the Rex release Shoal installed, and skips them with a warning
while Shoal has installed none. It finds your personal Rex config through
the environment of the shell you run it in, while the server's loader uses
the environment the daemon started with.

Without arguments, it checks the repository files of the space or repository
`config show` takes: the committed file of the worktree or checkout, and the
repository's local config. `--repo NAME` checks a
repository's local config and its checkout's committed file.

`config check FILE` checks one file in the place it sits: the global or
shared config, `rex.lua` or `shared/rex.lua`, a worktree's `.shoal.toml`
or `.shoal/config.toml`, or a repository's local config. A `.shoal/config.toml` counts as a worktree's
when its directory holds `.git`, else as a repository's local config. The
mode and rule files beside it count, as they would when Shoal loads it. A
repository's CI can thus check its committed file.

Only `--repo` needs a daemon. Without one, `config check` checks no
repository's files unless you name one.

`--json` returns `files`, each with its `layer`, `path`, `outcome` and, for an
invalid file, its `error`, and `combined`, the outcome of the combination,
while there are repository files.

## Read the configuration reference

`config reference` prints the
[configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md)
of the installed release. An agent without network access reads the options
there. `--json` returns the text as `reference`.

## Move agent settings to the current format

Move `[agent]` settings to `[agents]` and each `[agents.<name>]` table to
`[agents.profiles.<name>]`. Change dotted keys the same way. For example,
`agent.default` becomes `agents.default` and `agents.codex.model` becomes
`agents.profiles.codex.model`.

To keep a model or effort specific to the default agent, put it under the
selected profile. Putting it under `[agents]` shares it with every compatible
agent. Leave selectors such as `gate.agent` and `review.agent` unchanged.
Run `shoal config check` after editing the file.

## Edit the global config

```sh
shoal config set agents.default codex agents.effort high
shoal config set agents.profiles.claude.effort xhigh
shoal config set commands.check '["cargo", "test"]'
shoal config unset agents.default
```

`config set KEY VALUE [KEY VALUE...]` sets keys in the global file and creates
the file when it is absent. `config unset KEY...` removes keys or tables, so
lower layers or the defaults apply again. Neither needs a daemon.

A key uses TOML's dotted syntax. Quote a component that contains a dot. A value
uses TOML syntax, and one that is not a TOML value is a string. Quote an array
for the shell, as above.

An edit keeps unrelated settings and comments. It keeps the previous file as
`config.toml.backup`. A running daemon applies the edit at once.

One command applies its changes in order and validates the result once. Set
settings that depend on each other in one command:

```sh
shoal config set machine.simulators.profiles.phone.device '"iPhone 17"' \
  machine.simulators.profiles.phone.runtime '"iOS 27"' machine.simulators.default phone
```

An invalid result leaves both files unchanged. A scoped process edits the
config as its [`admin` permission](modes.md#permitted-actions) allows.

### Shared config

Without `--repo`, `--shared` makes `set` and `unset` edit the shared config, `shared/config.toml`
under the global config directory. Shoal saves the result only when it is valid
on its own and under this machine's global file. An edit of the global file checks it over the
shared config in turn. Only the user's own terminal edits the shared config.

## Replace or reload the global config

`config install <name>` replaces the whole global file with a packaged
template. `config reset` installs `default`. Both move the current file to
`config.toml.backup` without asking, replacing an older backup. An unknown name
fails and changes neither file. Shoal copies a template, so a package upgrade
leaves an installed file's edits alone. Neither command needs a daemon, and a
running daemon applies the new file at once.

After you edit the global or shared file by hand, run `config reload`. The
daemon then rereads both files and keeps its running agents and leases. An
invalid field or section is skipped, and malformed TOML makes a file absent.
Valid changes still apply. Skipped settings use the next layer or built-in
default, including permissions, without retaining stale values. The daemon
alerts you about each skipped setting and leaves your files intact. Every
reload prints the current diagnostics, including errors already reported by
an alert. Fix the reported errors, run `config check`, then reload again.
Scoped processes may run `config reload`.

## Store repository config outside Git

```sh
shoal repo config my-project                                 # Print the local config's path and contents
shoal config set setup.command scripts/setup --repo my-project
shoal config unset agents.default --repo my-project
shoal config set --repo r12 --shared labels '["ios", "mobile"]'
shoal config unset --repo r12 --shared labels
```

A repository's local config holds its settings outside every Git tree, for a
repository that won't accept `.shoal.toml` or for settings only you want. The
[configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#files-and-layers)
says where it lives and how it layers over each workspace's file.

`repo config [repository]` prints the file's path and contents. `--json`
returns `path` and `toml`, which is unset while the file does not exist.

`config set --repo NAME` and `config unset --repo NAME` edit the local config
as they edit the global file. Scoped processes read and change the
local config as their space's [`admin` permission](modes.md#permitted-actions)
allows. Add `--shared` to edit the [shared repository config](network.md#shared-repository-settings).
[Label edits](workspaces.md#labels) on repositories default to that shared layer.
