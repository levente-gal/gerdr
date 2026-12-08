# 0017: Every OS call goes through sys

## Context

gerdr calls the system from 56 files outside `src/sys`: `libc` for signals, sessions, `flock` and terminals, `/proc` for processes and sockets, `XDG_*` for folders, Unix sockets for herdr, the flow daemon and the phone, and tools by name (`sh`, `systemd-run`, `unshare`, `pasta`, `nsenter`, `cp --reflink`). The same reader of `/proc/<pid>/stat` is written five times, the start time worked out three ways. A port to macOS or Windows (herdr runs there) would touch every one of those files, and a fix to one copy misses the others.

## Decision

Every OS call gerdr makes goes through an **OS seam**: a module of `src/sys`, named by what it does, never by the tool that does it on Linux (`lock`, not `flock`; `isolate`, not `netns`; `watch`, not `inotify`).

- `process`, `shell`, `ipc`, `lock`, `dirs`, `fs`, `watch`, `tty`, `clock`, `host`, `net`, `service`, `isolate`, `notify`, `keyring`, `system_theme`, `sound`, `open`, `elevate`, `remote`.
- Layout: `src/sys/<seam>/mod.rs` is what the seam offers, with its doc lines and shared types. `unix.rs` holds what Linux and macOS share (signals, sessions, `flock`, sockets, modes), `linux.rs` what only Linux has (`/proc`, inotify, the parent-death signal, namespaces, systemd, D-Bus). `mod.rs` picks the impl at build time: `#[cfg_attr(target_os = "linux", path = "linux.rs")] mod imp;`, and `linux.rs` takes in `unix.rs` with `pub(crate) use super::unix::*`. A seam with one impl file stays one file until it needs a second.
- Interface: no `libc`, `std::os::unix` or `std::os::fd` type in a seam's pub signatures. They take std types (`Path`, `Command`, `File`, `Metadata`, `Duration`, `io::Result`) and the seams' own small ones (`Pid`, `Signal`, `Stat`, `FileId`, `Isolation`, `Local`). One exception: what the desktop's event loop polls gives its descriptor on unix (`AsFd`): `watch::FolderWatch`, the `ipc` sockets, and `notify::Notifier::fd`. The event loop is the frontend's, and needs a pollable source on every system.
- No macOS or Windows code yet: a port adds `macos.rs` or `windows.rs` and a `cfg_attr` line per seam, and no caller changes.

A test (`sys::guard::every_os_call_goes_through_sys`) scans `src/` outside `src/sys`, test code and comments aside, and fails on `libc::`, `os::unix`, `os::fd::`, `"/proc/`, `XDG_`, `cfg(target_os`, `cfg(unix`, `cfg(windows`, `UnixStream`, `UnixListener`, `dbus::`, `Command::new("sh")`, `Command::new("bash")`, the tool names `"systemd-run"`, `"systemctl"`, `"unshare"`, `"nsenter"`, `"pasta"`, `"xdg-open"`, `"pw-play"`, `"paplay"`, `"sudo"`, `"pkexec"`, and `--reflink`. `os::unix` stands for `std::os::unix` and catches the nested `use std::{os::unix::…}` too.

The files that still match are listed in `src/sys/allowed.txt`, one a line, `path  # why`. The test also fails on a listed file that no longer matches, so the list only shrinks. Its reasons:

- `wave 1: <group>`: to move onto the seams (see `docs/os-seams-wave1.md`).
- `frontend`: the window, not the OS: smithay, Wayland, winit, X11, the Wayland clipboard (`sys::clipboard`), niri activation (`sys::activate`), `sys::host_idle`, fontconfig, `WAYLAND_DISPLAY` and `DISPLAY` passed to panes. Out of scope until the desktop is a cargo feature that a headless build leaves out.
- By design: herdr is told `XDG_CONFIG_HOME`, its own interface on every system (`panes/herdr.rs`); `"sudo"` in `projects/mod.rs` is a word of the rerun deny list, not a call.

Also by design, though the guard doesn't match them: git stays behind ADR 0003's runner, and `docker` or `podman` stay in `feature/sandbox` (they are the same on every system). Scripts gerdr sends to another machine (`sys::remote`, the sandbox's scripts there) take it for a Linux one with a POSIX shell.

## Why

- Locality: a fix to how a process is read or a socket is made lands once and reaches every caller.
- A port is new files, not a sweep through callers: the seams' interface is already what another system has to give.
- The guard keeps a new caller from going around a seam; the allow-list shows what is left, and can only shrink.

## Consequences

- During wave 1 both forms live side by side: the old `process::kill_group(i32, i32)` and `kill_pid` beside `signal_group` and `signal`, `panes::desktop::shell_quote` and `panes::herdr::{config_home, runtime_dir}` as re-exports of `sys::shell::quote` and `sys::dirs`. The seams allow `dead_code` until their callers come.
- The user's folders follow the XDG spec everywhere: a relative `XDG_*` value is ignored, where some readers took it.
- The guard reads text, not code: a tool name in a message or a section label matches too, and is moved or said otherwise.
