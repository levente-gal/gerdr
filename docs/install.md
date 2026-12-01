# Installing gerdr

gerdr is one binary, but it runs other programs: herdr keeps the
terminals, Alacritty shows them, Zed is the editor, and a few more tools
serve single features. This page lists all of them, what gerdr uses each
one for, and how to install them on Fedora, Ubuntu and Arch Linux.

Package names were checked for Fedora 44, Ubuntu 24.04 LTS and later, and
Arch Linux in December 2026. Other releases may name them differently.

## What gerdr needs

### To build

| Tool | What it is for |
| --- | --- |
| Rust 1.89 or newer, with `cargo` | Building gerdr. Its dependencies need 1.89. |
| A C compiler (gcc) | The SQLite, D-Bus and zstd libraries built into gerdr. |
| libxkbcommon headers | Keyboard layouts. gerdr links the system's libxkbcommon. |

### To run

| Tool | What it is for |
| --- | --- |
| A Wayland desktop | gerdr opens as a window in it: GNOME, KDE Plasma, niri, Sway or another. |
| EGL and OpenGL ES (Mesa), libxkbcommon | Drawing the window, and keyboard layouts. Every Wayland desktop has them. |
| fontconfig (`fc-match`) and a sans-serif and a monospace font | gerdr's own text. Without them its labels are blank. |
| [herdr](https://github.com/herdrdev/herdr) 0.9 or newer | The terminals' sessions. Shells, servers and agents keep running when gerdr quits. |
| [Alacritty](https://alacritty.org) | Draws each terminal pane. |
| [Zed](https://zed.dev), as `zed` on your `PATH` | The editor in each workspace's first tab. |

### Recommended

gerdr runs without these, and loses only what the second column says.

| Tool | What it is for |
| --- | --- |
| git | The repositories panel, worktrees, diffs and features. |
| zenity | Folder and file pickers: opening a folder, attaching files to a chat. |
| gsettings (GLib) | Following the desktop's icon theme, and its light or dark mode where the desktop portal doesn't tell it. |
| `pw-play` (PipeWire) or `paplay` (PulseAudio), and the freedesktop sound theme | A sound when an agent needs you or finishes. |
| A notification daemon | Desktop notifications. GNOME and KDE have one; on niri or Sway, use mako, dunst or swaync. |
| xdg-open (xdg-utils) | Opening links in your browser. |
| A systemd user session | Capping the herdr server's memory. Without it, herdr runs uncapped. Also starting and stopping the phone view's service. |

### For single features

| Tool | Feature |
| --- | --- |
| [GitHub CLI](https://cli.github.com) (`gh`) | Pull requests, CI runs and GitHub tickets in the inbox, and the pull request Ship opens. Sign in with `gh auth login`. |
| curl | Linear tickets in the inbox, and the phone view's notifications. |
| Chromium or Brave, not a Flatpak | Web panes gerdr steers: back, forward, reload, copy the URL. gerdr adds its extension to a browser profile of its own. Google Chrome doesn't load it since Chrome 137. |
| [wprs](https://github.com/wayland-transpositor/wprs) (`wprsd`, `wprsc`) | Kept apps (`[keep]` in the settings), which run on across gerdr restarts. |
| [xwayland-satellite](https://github.com/Supreeeme/xwayland-satellite) | Apps that speak only X11, such as FreeCAD. |
| [zoxide](https://github.com/ajeetdsouza/zoxide) | Your most-used folders in Find and switch (prefix `F`). |
| ssh and rsync | Worker machines (`[machines]` in the settings), where agents, checks and sandboxes run on another computer. That machine needs an SSH server, herdr 0.9 or newer, git, rsync and the agent CLIs. For a sandbox it needs bash and the sandbox's tools below too. |
| Podman with podman-compose, or Docker with its Compose plugin | Manual test's sandbox: a private copy of the project's containers. |
| pasta (from passt), and unshare and nsenter (from util-linux) | The sandbox's own network. |
| [Tailscale](https://tailscale.com) | The phone view (see [phone.md](phone.md)). |
| mise, fnm or nvm; poetry or pipenv | A new terminal's Node version and Python venv, as the repository pins them. gerdr uses the ones you already have. |


### Agent CLIs

Install the ones you use. gerdr offers each one it finds on your `PATH`.
Most also need their herdr integration, so that gerdr finds their chats.

| Agent | Command | herdr integration |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/setup) | `claude` | `claude` |
| [Codex](https://github.com/openai/codex) | `codex` | `codex` |
| [Cursor CLI](https://cursor.com/cli) | `cursor-agent` | `cursor` |
| Cursor CLI over ACP | `cursor-acp`, a link to gerdr that `install.sh` makes; it runs `cursor-agent acp` | none |
| [OpenCode](https://opencode.ai/docs/) | `opencode` | `opencode` |
| [pi](https://github.com/earendil-works/pi) | `pi` | `pi` |
| [Antigravity CLI](https://antigravity.google/docs/getting-started?tab=cli) | `agy` | `antigravity-cli` |

gerdr also offers these when they are on your `PATH`, but doesn't read
their chats: `copilot`, `amp`, `qwen`, `kimi`, `grok`, `kiro-cli`,
`cline`, `mastracode`, `droid`, `aider`, `goose` and `crush`. Add any
other under `[agents]` in the settings.

gerdr adds its own hooks to the agents' settings, so that it sees what
they do. To turn that off, set `agent_hooks = false` under `[ui]`.

## Install commands

Each distribution's block has four parts: build, run, recommended and
single features. Skip the parts you don't need. The tools after the
blocks come from their own installers on every distribution.

### Fedora

```sh
# Build
sudo dnf install gcc libxkbcommon-devel rust cargo

# Run
sudo dnf install mesa-libEGL libxkbcommon fontconfig google-noto-sans-fonts \
  google-noto-sans-mono-fonts alacritty

# Recommended
sudo dnf install git zenity glib2 pipewire-utils sound-theme-freedesktop \
  xdg-utils

# Single features
sudo dnf install gh curl chromium zoxide rsync openssh-clients podman \
  podman-compose passt util-linux xwayland-satellite tailscale
```

Zed isn't in Fedora's repositories: use its installer (see
[Everywhere](#everywhere)).

### Ubuntu

Ubuntu's own Rust is too old for gerdr, so install it with rustup.

```sh
# Build
sudo apt install build-essential libxkbcommon-dev curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Run
sudo apt install libegl1 libwayland-egl1 libxkbcommon0 fontconfig \
  fonts-noto-core fonts-noto-mono alacritty

# Recommended
sudo apt install git zenity libglib2.0-bin pipewire-bin \
  sound-theme-freedesktop xdg-utils

# Single features
sudo apt install curl zoxide rsync openssh-client podman podman-compose \
  passt util-linux
```

Ubuntu has no package for these:

- **Zed** and **Tailscale**: use their installers (see
  [Everywhere](#everywhere)).
- **GitHub CLI**: Ubuntu's own `gh` package is too old to work. Add
  GitHub's apt repository as
  [its install page](https://github.com/cli/cli/blob/trunk/docs/install_linux.md#debian)
  shows, then `sudo apt install gh`.
- **Chromium**: Ubuntu's comes as a Snap, and gerdr's web panes were not
  tried with one. Brave's apt repository installs a plain browser. Google
  Chrome's `.deb` does too, but Chrome doesn't load gerdr's extension.
- **xwayland-satellite**: build it from
  [its repository](https://github.com/Supreeeme/xwayland-satellite). It
  needs Xwayland 23.1 or newer, xcb, xcb-util-cursor and clang:

  ```sh
  sudo apt install xwayland libxcb1-dev libxcb-cursor-dev clang libclang-dev
  git clone https://github.com/Supreeeme/xwayland-satellite
  cd xwayland-satellite
  cargo build --release
  install -m 755 target/release/xwayland-satellite ~/.local/bin/
  ```

### Arch Linux

```sh
# Build
sudo pacman -S --needed base-devel rustup libxkbcommon
rustup default stable

# Run
sudo pacman -S --needed mesa wayland libxkbcommon fontconfig noto-fonts \
  ttf-dejavu alacritty zed

# Recommended
sudo pacman -S --needed git zenity glib2 pipewire-audio \
  sound-theme-freedesktop xdg-utils

# Single features
sudo pacman -S --needed github-cli curl chromium zoxide rsync openssh podman \
  podman-compose passt util-linux xwayland-satellite tailscale
```

Arch's Zed package names its command `zeditor`. gerdr runs `zed`, so link
it:

```sh
ln -s /usr/bin/zeditor ~/.local/bin/zed
```

### Everywhere

These install the same way on all three. The installers for herdr, Zed
and the agent CLIs put their commands in `~/.local/bin`, except where a
comment below says otherwise.

```sh
# herdr (not in any distribution's repositories)
curl -fsSL https://herdr.dev/install.sh | sh

# Zed, on Fedora and Ubuntu
curl -f https://zed.dev/install.sh | sh

# Tailscale, on Ubuntu (Fedora and Arch have it above)
curl -fsSL https://tailscale.com/install.sh | sh
```

wprs has no packages. Build it from
[its repository](https://github.com/wayland-transpositor/wprs). It pins
its own Rust version, which rustup fetches by itself. It needs the
libwayland and libxkbcommon headers and pkg-config:
`libwayland-dev libxkbcommon-dev pkg-config` on Ubuntu,
`wayland-devel libxkbcommon-devel pkgconf-pkg-config` on Fedora. Arch's
packages above have them.

```sh
git clone https://github.com/wayland-transpositor/wprs
cd wprs
cargo build --profile=release-lto
install -m 755 target/release-lto/wprsd target/release-lto/wprsc ~/.local/bin/
```

The agent CLIs:

```sh
# Claude Code
curl -fsSL https://claude.ai/install.sh | bash

# Codex
curl -fsSL https://chatgpt.com/codex/install.sh | sh

# Cursor CLI: installs agent and cursor-agent
curl https://cursor.com/install -fsS | bash

# OpenCode: installs to ~/.opencode/bin, so link it onto your PATH
curl -fsSL https://opencode.ai/v2/install | bash
ln -s ~/.opencode/bin/opencode ~/.local/bin/opencode

# pi: needs Node.js 22.19 or newer, and offers to install it when it's
# missing. It puts pi in ~/.pi/agent/bin and offers to add that to your
# shell's PATH; the link also reaches gerdr started from an app launcher.
curl -fsSL https://pi.dev/install.sh | sh
ln -s ~/.pi/agent/bin/pi ~/.local/bin/pi

# Antigravity CLI
curl -fsSL https://antigravity.google/cli/install.sh | bash
```

Then add herdr's integration for each agent you installed:

```sh
herdr integration install claude
herdr integration install codex
herdr integration install cursor
herdr integration install opencode
herdr integration install pi
herdr integration install antigravity-cli
```

## Then

1. Make sure `~/.local/bin` is on your `PATH`. gerdr and most of the
   installers above put their commands there.
2. Sign in to the GitHub CLI, if you installed it: `gh auth login`.
3. Build and install gerdr: `./install.sh` (see the
   [README](../README.md#install)).

## Common problems

### Running out of inotify instances

Zed saying "Could not start inotify", or a terminal showing "Unable to
watch config file: Too many open files", means your user has no inotify
instances left. The limit is 128 by default, and each terminal pane takes
one to follow its Alacritty config. gerdr warns at 85% of the limit. To
raise it, press "How to fix" on the warning, or run:

```sh
echo fs.inotify.max_user_instances=1024 | sudo tee /etc/sysctl.d/90-gerdr-inotify.conf
sudo sysctl -p /etc/sysctl.d/90-gerdr-inotify.conf
```

To undo it, delete that file and reboot.

To use fewer instead, set `live_config_reload = false` under `[terminal]`,
or use the launcher's "Turn off terminal config reload" row. New terminals
then read their config once. Open ones let go of theirs when gerdr
restarts.

### A worker machine "doesn't allow forwarding"

gerdr reaches a worker machine's herdr through an SSH forward. Set
`AllowTcpForwarding yes` in that machine's `sshd_config`. With SELinux
there, as on Fedora, SELinux can refuse the forward too. Its journal says
what it refused:

```sh
journalctl | grep "SELinux is preventing sshd"
```

### The sandbox can't start its network

"unshare made no namespace" means the system doesn't let your user make
namespaces. To see why, run this in a terminal:

```sh
unshare --user --map-current-user --net true
```
