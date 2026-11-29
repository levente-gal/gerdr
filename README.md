# gerdr

gerdr is a nested Wayland compositor for working on code. It shows your
editor, terminals, coding agents and other apps together in one window.

A sidebar lists **workspaces**: project folders, grouped into **projects**.
Each workspace has tabs. A workspace's first tab tiles Zed (top 70%) over a
terminal (bottom 30%). Each tab after that starts with one terminal. Split any
pane right or down. The new half gets a terminal in the workspace folder, or
any other Wayland app you launch into it.

Terminals live in a [herdr](https://github.com/herdrdev/herdr) session of
gerdr's own. Shells, servers and agents keep running when gerdr quits, and
they come back when it starts again.

## What's in it

- **Agents.** Claude Code, Codex, cursor-agent, opencode and other
  agent CLIs on your `PATH` start from a workspace's AI button. Each runs in
  its own tab. Running agents, Cursor chats and T3 Code threads show as
  sidebar cards, with a dot that says when one needs you. Any agent's pane
  shows as a chat in its place (prefix `E`, or its Chat button): read,
  fold tool calls, reply and answer its menus, its screen a key away.
- **Repositories panel** (prefix `G`). Status of every repository in the
  workspace, a diff of all of them in one view, staging, commits, stashes, a
  commit log and a branch picker. The diff has vim keys (search, yank,
  delete, restore) and review comments you can copy for an agent. An open
  feature's worktrees sit folded under its heading, which sums up their
  changes, commits to push and anything that needs a look; shipped features
  wait folded under Shipped at the end. Ctrl+F filters
  the list by repository, feature or branch name.
- **Worktrees** (prefix `W`). Create, open, check out and delete git
  worktrees.
- **Inbox** (prefix `I`). One place for agents that wait on you, repositories
  to push or pull, pull requests, CI runs, tickets (GitHub, Linear) and
  errors from your services.
- **Features** (prefix `Shift+F`). Take a feature from discovery to a merged
  branch in nine stages, with agents doing the work. A stage's agent is Claude
  Code, Cursor or T3 Code, picked on its page with its model. T3 Code opens
  its prompt as a draft in its app, set to the model picked, and you send it.
  See [docs/features.md](docs/features.md) for the whole workflow.
- **AI work stats** (prefix `U`). gerdr keeps what each feature's agents
  did: their chats, the lines typed into them, stage files, check logs. The
  stats panel shows it by feature, by agent and model, and by check. See
  [AI work](#ai-work).
- **Web panes.** A Chromium extension lets gerdr steer browser panes: back,
  forward, reload and copy the URL.
- **Kept apps.** Apps such as Cursor can keep running across gerdr restarts
  through [wprs](https://github.com/wayland-transpositor/wprs).

## Requirements

- Linux with a Wayland session. gerdr opens as a window in it.
- A Rust toolchain with edition 2024 (Rust 1.85 or newer).
- `herdr` and `alacritty` on your `PATH`, for terminals.
- `zed` on your `PATH`, for project workspaces.
- Optional: `git` (repositories panel), `gh` (pull requests, CI and tickets),
  `wprsd` and `wprsc` (kept apps), `xwayland-satellite` (apps that speak only
  X11, such as FreeCAD), and the agent CLIs you use.

## Install

```sh
./install.sh
```

The script builds a release binary and installs it to `~/.local/bin/gerdr`. It
also adds a desktop entry and an icon under `~/.local/share`, so app launchers
list gerdr. Run it again to update.

To build only:

```sh
cargo build --release
```

## Run

```text
usage: gerdr [--project <name>] [--attach] [--] [folder…]
  --project <name>  show this project (created if new)
  --attach          join a project even if another gerdr has it open
  -h, --help        show this help
  -V, --version     show the version
```

Folders given on the command line open as workspaces. Each project can be
open in one gerdr at a time. Use `--attach` to join one that is already open.

## Keys

Most actions are a prefix key, then one key. The prefix is `Ctrl+B` by
default. Press the prefix, then `?` to keep the full list on screen. A few to
start with:

| After the prefix | Action |
| --- | --- |
| `C` | Open a new tab |
| `V` / `-` | Split the pane right / down |
| `H` `J` `K` `L` | Focus the pane left / down / up / right |
| `X` | Close the pane |
| `Z` | Zoom the pane, or unzoom |
| `Shift+A` | Start an agent |
| `F` | Find and switch |
| `R` | Run an app in a split |
| `Shift+N` | Open a folder as a workspace |
| `Shift+P` | Choose a project |
| `G` / `W` / `I` | Open repositories / worktrees / inbox |
| `Shift+Q` | Quit |

## Configuration

Settings are in `$XDG_CONFIG_HOME/gerdr/config.toml`
(`~/.config/gerdr/config.toml` by default). gerdr runs without the file. An
example:

```toml
[keys]
prefix = "Ctrl+A"
new-tab = "t"

[apps]
# Run by `sh` in the workspace folder.
browser = "firefox http://localhost:3000"

[ui]
theme = "system"      # or "light" or "dark"
density = "compact"   # or "comfortable", the default
zoom = 1.25           # everything drawn bigger, panes too; Prefix Alt+= / Alt+- / Alt+0
text_size = 19        # gerdr's own text, 12 to 24 (17); Prefix Alt+Shift+= / - / 0

[agents]
claude = "claude --dangerously-skip-permissions"

[keep]
apps = ["cursor"]
```

The other sections are `[git]`, `[inbox]`, `[services]`, `[t3]`, `[terminal]`,
`[fixes]`, `[notifications]`, `[skills]` (the skills each feature stage's agent is
told to work by, and the repository Install skills clones them from into
gerdr's own folder) and `[effort]`
(the effort a new feature's stages start Claude Code on). The comments at the top of `src/config.rs` and
`src/keys.rs` describe every key.

Other files:

- Projects: `~/.local/share/gerdr/projects/<id>.json` and `state.json`
- Log: `$XDG_STATE_HOME/gerdr/gerdr.log` (`~/.local/state/gerdr/gerdr.log`)

### AI work

gerdr keeps the AI work of every feature in
`~/.local/share/gerdr/ai-work/<project>/<feature>/`: what happened, the
prompts and files sent, stage files, check and setup logs, and a copy of
each agent's chat. It stays when the feature is removed. `index.sqlite`
beside the projects is drawn from those files for the stats panel (prefix
`U`, Ctrl+R in it draws it again).

- It is private. Folders are 0700 and files 0600, as chats can hold
  secrets. Nothing of it is sent to worker machines. When you take a feature
  over from another machine, its AI work comes from there to this one.
- It grows. Chats are compressed, and a busy feature takes about 10 to
  20 MB.
- Claude Code deletes its chats after 30 days unless `cleanupPeriodDays` is
  set in `~/.claude/settings.json`. gerdr copies them while it runs, so a
  chat is kept once gerdr has seen it.
- You choose what stays. The stats panel's Features tab shows what each
  feature's AI work takes on disk. Its trash button (or Del) deletes it on
  this machine, after asking. A feature still at work goes on keeping what
  its agents do from then on. A copy another machine kept stays there, and
  comes back here if you take the feature over from it.

### Running out of inotify instances

Zed saying "Could not start inotify", or a terminal showing "Unable to watch
config file: Too many open files", means your user has no inotify instances
left. The limit is 128 by default, and each terminal pane takes one to follow
its Alacritty config. gerdr warns at 85% of the limit. To raise it, press "How
to fix" on the warning, or run:

```sh
echo fs.inotify.max_user_instances=1024 | sudo tee /etc/sysctl.d/90-gerdr-inotify.conf
sudo sysctl -p /etc/sysctl.d/90-gerdr-inotify.conf
```

To undo it, delete that file and reboot.

To use fewer instead, set `live_config_reload = false` under `[terminal]`, or
use the launcher's "Turn off terminal config reload" row. New terminals then
read their config once. Open ones let go of theirs when gerdr restarts.

## Development

```sh
cargo test
```

To try a change at near-release speed, `cargo build --profile fast` builds
`target/fast/gerdr` in about a quarter of the time. Its painting is about
twice as slow as release, so install with `install.sh`.

To compare how much two builds draw, start each with `GERDR_BENCH=<file>`:
every second gerdr writes a JSON line there with its frames, those that
changed pixels, and the time spent building and drawing them
(`src/bench.rs` lists the fields).

`docs/ux-conventions.md` gives the UX rules gerdr follows.
`docs/feature-checklist.md` turns them into a checklist for each new feature.

## License

MIT. See [LICENSE](LICENSE). The agent logos in `assets/agents/` keep their
own license (see `assets/agents/LICENSE`).
