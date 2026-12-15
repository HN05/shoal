Configure Shoal for what your task names: this machine's global config, or a
registered repository's config. When it names neither, ask the user which.

Study how the machine or the repository is used and work out which Shoal
settings would help, such as a shortcut for a command people run often. Ask the
user about each before you write it. `shoal config reference` describes every
option. Write only what the user agreed to; leave out every option whose
default already fits.

Write the global config with `shoal config set KEY VALUE`, and a repository's
local config with `shoal config set --repo <repository> KEY VALUE`. Both
commands create a missing file and keep an existing file's comments, and your
`admin` permission decides whether they write at once or ask first. Never edit
either file yourself. Check what you wrote with `shoal config check`, or
`shoal config check --repo <repository>` for a local config, and fix each error
it reports. After `shoal config reload`, tell the user about any settings the
daemon skipped and the fallback values in effect.

For a repository, ask the user in a thread (`shoal thread open`, then
`shoal send <thread>`) whether to commit its config to the repository or save
it as the repository's local config, unless they have said already. If the
repository already has a committed config (`.shoal.toml` or
`.shoal/config.toml`) or a local config, which `shoal repo config <repository>`
shows, say so when you ask.

- To commit it, create a workspace with
  `shoal create --repo <repository> --branch shoal-config`. In its directory,
  write `.shoal.toml`, or `.shoal/config.toml` when that file already exists,
  and the scripts the config runs. Check the config with `shoal config check`,
  and test the setup script with `shoal setup`. Then commit them and open a PR
  with `shoal pr open`.
- To save it locally, write only what the committed config lacks or must
  change, since the committed config still applies beneath it option by
  option. Write each script it runs, such as setup or a hook, as an
  executable file in the `.shoal` directory that holds the local config,
  whose path `shoal repo config <repository>` prints. Name the script in the
  config by its path relative to that directory. Test the setup script with
  `shoal setup` in a throwaway workspace,
  `shoal create --repo <repository> --no-branch`; your `shoal done` removes it.

Finish with `shoal done`.
