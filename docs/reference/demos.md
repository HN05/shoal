# Demos

Use a demo to let someone try a command in your workspace. Shoal keeps
it running after you disconnect and restarts it when it exits. Spaces without
a worktree cannot run demos.

```sh
shoal demo ls
shoal demo start preview -- sh
shoal demo send preview $'pwd\r'
shoal demo screen preview
shoal demo stop preview
```

This starts an interactive shell and sends `pwd` followed by Enter in
Bash or Zsh. Choose an unused name. **Starting a demo replaces any demo
with the same name.** To try one that's already running, use
`shoal demo open preview` before stopping it.

## Start a demo

Run `shoal demo start NAME` for a configured
[demo](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#demos).
Omit the name if there's only one. Arguments after `--` supply or
replace the command. Use `--workspace W` to select a workspace.

Override the configuration with `--preset`, `--scheme`, repeated `--port`
flags or a shell command in `--opener`. Add `--open` to open the demo
once the command starts. A failed start opens nothing. Check the last
screen lines in the error if the command never ran.

For example, serve the current directory on loopback. Run this only in
a directory whose contents you intend to share.

```sh
shoal demo start site --preset web -- sh -c 'python3 -m http.server "$PORT" --bind 127.0.0.1'
shoal demo open site
shoal demo stop site
```

## Presets

A demo's preset sets up how it reaches the user:

| Preset | Sets up |
|---|---|
| `server` | Reserves a TCP port and passes it as `PORT`. The port takes the demo's name, or is the first of `ports`. Opening prints `localhost:<port>`, and over SSH the `ssh -L` command that forwards it to your machine. |
| `web` | A `server` for a page you open in a browser. Opening prints `http://localhost:<port>`, or `https://` with `scheme = "https"`. |
| `simulator` | Leases the workspace's `default` simulator and passes its UDID as `SHOAL_SIM_UDID`. The command installs and launches the app and follows its log. Opening brings the device forward in Simulator, or starts the demo's [viewer](#simulator-viewer) over SSH and from another machine. |

A demo's `ports` are [port reservations](resources.md#ports) that
Shoal makes before the demo starts. When a configured port is in use, Shoal
reserves another free one.

A `simulator` demo leases its device as `shoal acquire sims` does, and
`--queue` waits for one. It takes over a lease an agent acquired, which then
ends with the demo. A lease the user acquired keeps
[its own rules](resources.md#who-holds-a-lease).

## Open a demo

```sh
shoal demo open [NAME] [--workspace W]
```

`shoal demo open` opens the running demo `NAME`. Without a name, it offers a
picker of the running demos: those of the current workspace, or of every
workspace outside one. Opening never starts, replaces or reloads a demo. When
no demo `NAME` runs, it fails and names the `shoal demo start` command that
starts it.

Opening a demo on this machine needs a terminal and takes the first of these
that applies:

1. The demo's `open` command runs in the workspace, with the demo's variables.
2. The demo's [preset](#presets) opens it its own way.
3. Shoal shows the demo where it runs, as [`shoal attach`](agents.md#attach-to-an-agent) shows a
   session. Inside the demo's host, the host focuses its place. From another
   terminal, Shoal attaches to the place, or shows it where the host shows its
   places, such as Rex's Mac app.

### Simulator viewer

A simulator demo's viewer shows its device in a browser and takes touches,
rotation and hardware buttons. The viewer is serve-sim, unless the demo's
`viewer` names another command.

The viewer starts when someone first opens the demo over SSH, from another
machine or from an app. It listens on loopback, on a port reserved under the
demo's name, as the opener would reserve it. A port that needs approval refuses
the open until it is approved. The viewer then runs until the demo stops, and
a demo nobody opens runs none.

Over SSH, opening prints the viewer's URL and the `ssh -L` command that
forwards it. Without serve-sim, the demo keeps running and opening fails,
naming the command that installs serve-sim.

### A demo on another machine

`shoal demo open [NAME] --workspace W` opens a demo that another
[machine of the network](network.md) runs.

For a `server`, `web` or `simulator` demo, Shoal listens on this machine's
loopback and prints the local `localhost` address or URL. It takes the demo's
own port number, or its viewer's, when that is free, and any port otherwise.
It carries each connection to the demo through the hub, both ways and unread,
so WebSockets work. It runs until Ctrl-C.

An agent runs it in the foreground for a demo in its scope. With `--json`, it
first prints the demo's `name`, its `machine`, the local `location` and the
`port`.

A terminal demo opens in your terminal, which it needs, as `shoal attach`
opens a session on another machine.

A demo whose machine is offline fails at once. The error names the machine and
when the hub last saw it.

## List and drive demos

`shoal demo ls` lists the configured and running demos. In JSON, each running
demo has its `kind`: `terminal`, `server`, `web` or `simulator`. A web demo
adds its `url`, and a simulator demo its `viewer`.

`shoal demo screen NAME [--lines N] [--workspace W]` prints the last `N` lines
of the demo's screen (50 by default). You can read a demo on another joined
machine without a local terminal session.

`shoal demo send NAME KEYS [--workspace W]` types into the demo, also one on
another joined machine.

A scoped caller lists the demos of any workspace it [reads](../design/permissions.md#reaching-any-space) and
reads their screens. It opens a demo, and types into one, only in the
workspaces it controls.

## Where a demo runs

Shoal uses a background place in the caller's [terminal host](terminals.md#queued-starts)
or `terminal.default_host`. If the host is unavailable, check that its
program is on `PATH`. A server or web demo without a custom opener prints
its address before each run.

An exit within ten seconds doubles the restart delay from one second
up to thirty seconds. Stop the demo to end the restart loop.

## When a demo ends

`shoal demo stop [NAME]` stops one demo, or every demo of the workspace. A
demo that is still starting stops too, and its start fails.
`shoal stop`, [`shoal done`](completion.md) without `--keep-demos` and the
workspace's removal also end its demos. A demo's session ends with it.

A running demo keeps its workspace from idle cleanup, as other commands do.

When Shoal fails to close a demo's session, it notifies you. It retries the
close at daemon startup and on `shoal cleanup`, even while the workspace still
exists.
