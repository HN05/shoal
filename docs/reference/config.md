# Configuration

Use `shoal config show` to find the setting to change and `shoal config check`
to validate an edit. For options, defaults and [file precedence][files], run
`shoal config reference` to read the installed release's guide offline.

[files]: ../../crates/shoal-cli/src/cli/commands/configuration/reference.md#files-and-layers

## Set up config

```sh
shoal start -m configure --prompt "Configure this machine's global config"
shoal start -m configure --prompt "Configure my-project"
```

A [configure chat](modes.md#the-configure-mode) asks before writing settings.
Use `--machine` to start the chat where the files should change. For a
repository, choose whether to commit the settings or
[save them outside Git](#store-repository-config-outside-git).

- **Commit** opens a PR from a child workspace with the config and scripts.
- **Save locally** writes them in the registration's `.shoal` directory
  and uses a temporary workspace to test setup.

## Inspect effective configuration

```sh
shoal config show 3
shoal config show --repo my-project
```

Each entry shows its effective value and source layer. For modes and rules,
look for the combined text, highest contributing layer and source file.
Warnings flag repeated instructions and skipped settings. With `--json`,
entries include `key`, `value`, `layer` and, for file templates, `file`.

Without a target, Shoal uses your space or current repository and otherwise
offers a workspace picker. Use `.` for the current workspace or `--repo r.`
for the current repository's registered checkout.

## Check config files

```sh
shoal config check
shoal config check --repo my-project
shoal config check .shoal.toml
```

A check applies nothing and exits 1 on validation errors. It always checks
the shared global file and the machine's global file over it. Choose which
repository layers to include.

| Argument | Additional files |
| --- | --- |
| None | Current worktree or checkout and its registration's local and shared settings, when the daemon can locate them |
| `--repo NAME` | Registered checkout and its registration's local and shared settings. Requires a daemon |
| Worktree file | That worktree's settings, including nearby rules and modes |
| Registration's local or shared file | Both repository settings files outside Git, where present |
| Global or shared global file, `rex.lua` or `shared/rex.lua` | No repository files |

For `.shoal/config.toml`, Shoal looks for `.git` beside `.shoal` to identify
a worktree. Pass a worktree file in CI to check it without a daemon.

Shoal checks repository files separately, then together over the global
settings. A combination can fail even when each file passes, for example
if different files set incompatible port range limits. Fix invalid files
and rerun to cover any `unchecked` results. JSON output lists `files` and,
for a repository, the `combined` result.

Checks also cover [Rex Lua files](terminals.md#rex-config). Without a Shoal-installed
Rex release, Shoal warns and skips existing Lua files. Your shell and the
daemon may locate different personal files if their environments differ.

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

Shoal applies changes in order and validates the result once. Put dependent
settings in one command. An invalid edit leaves the file and backup intact.
A successful edit preserves unrelated settings and comments, saves the old
file as `config.toml.backup` and requests a reload if the daemon is running.
A scoped process needs [admin permission](modes.md#permitted-actions).

### Shared config

Add `--shared` to edit `shared/config.toml` under the global config directory.
Shoal checks the shared file alone and the machine's file over it.
Only the user's own terminal can edit shared settings.

## Replace or reload the global config

**Save any backup you need first.** `shoal config install <name>` replaces
the global file with a packaged template. `shoal config reset` installs
`default`. Both save the old file as `config.toml.backup`, overwriting any
previous backup without asking. An unknown template leaves both files intact.

After manual global or shared global edits, run `shoal config check`, fix
errors, then run `shoal config reload`. Running agents and leases continue.
If an automatic reload fails after a save, retry the reload. Repository
edits apply on the next read.

**Check permissions after a config error.** Startup and reload skip invalid
fields or sections and ignore an entire file for malformed TOML. Valid
changes apply. A skipped value falls back to a lower layer or default,
which can grant more access. Shoal leaves the file intact and discards the
old value. Reload prints current errors even if you already saw the alert.
Repair, check and reload again.

## Store repository config outside Git

```sh
shoal repo config my-project                                 # Print the local config's path and contents
shoal config set setup.command scripts/setup --repo my-project
shoal config unset agents.default --repo my-project
shoal config set --repo r12 --shared labels '["ios", "mobile"]'
shoal config unset --repo r12 --shared labels
```

Use `--repo NAME` for settings that should override every worktree on this
machine. Relative setup and hook paths start in the local file's `.shoal`
directory. `repo config` prints the path and contents (`path` and `toml`
in JSON). Scoped access follows [admin permission](modes.md#permitted-actions).

Add `--shared` to sync [repository settings](network.md#shared-repository-settings)
across registrations with the same origin. Local settings still win.
To clear shared settings, unset the keys. Deleting the file brings the
agreed copy back on sync.
[Label edits](workspaces.md#labels) on repositories default to that shared layer.
