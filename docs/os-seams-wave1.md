# OS seams, wave 1: what replaces what

Wave 0 made the seams in `src/sys` (ADR 0017). Wave 1 moves the callers onto them: each group converts the files `src/sys/allowed.txt` gives it, then removes their lines from the list. `src/sys/` and `allowed.txt` are read-only for wave 1 groups (only removing your own lines): a missing seam function is reported, and the call stays.

Done for a group: build, `cargo clippy --all-targets`, tests, and none of its files in `allowed.txt` (`cargo test sys::guard` says which lines are left, and which to remove).

Move code, don't rewrite it: the Linux behaviour stays as it is. Keep each caller's error handling.

## Patterns

| What the caller has | What it uses now |
|---|---|
| `Command::new("sh").arg("-c").arg(line)` | `sys::shell::line(line)` (more `.arg`s are `$0`, `$1`…) |
| `Command::new("sh").arg("-s")` | `sys::shell::script()` |
| `Command::new("sh")` with other args | `sys::shell::command()` |
| `"sh"` in a line it builds (`exec sh -c …`) | `sys::shell::NAME` |
| `shell_quote(…)` | `sys::shell::quote` (the old name stays a re-export in `panes::desktop`) |
| `$SHELL` read here | `sys::shell::login()` |
| `.process_group(0)` (`CommandExt`) | `sys::process::new_group(&mut cmd)` |
| `pre_exec` + `libc::setsid()` | `sys::process::detach(&mut cmd)` (not with `new_group`) |
| `pre_exec` + `prctl(PR_SET_PDEATHSIG)` | `sys::process::die_with_parent(&mut cmd)` |
| spawn in a session, reap on a thread | `sys::process::spawn_detached(&mut cmd, log)` |
| `kill_pid(pid, libc::SIG…)` | `sys::process::signal(Pid(pid), Signal::…)` (`.is_ok()` for the bool) |
| `kill_group(group, libc::SIG…)` | `sys::process::signal_group(Pid(group), Signal::…)` |
| `libc::kill(pid, SIGTERM)` with the error said | `sys::process::signal(Pid(pid), Signal::End)` (an `io::Error`) |
| `SIGTERM` / `SIGKILL` / `SIGINT` / `SIGSTOP` / `SIGCONT` | `Signal::{End, Kill, Interrupt, Pause, Resume}`; `Signal::name()` is `"TERM"`… for `kill -s` lines |
| `libc::kill(pid, 0) == 0` | `sys::process::can_signal(Pid)` |
| `kill(pid, 0) == 0 \|\| EPERM`, `/proc/<pid>` exists | `sys::process::exists(Pid)` |
| `kill(-group, 0)`, not `ESRCH` | `sys::process::group_exists(Pid)` |
| `libc::getpgid(pid)` | `sys::process::group_of_pid(Pid) -> Option<Pid>` |
| `ExitStatusExt::signal()` | `sys::process::exit_signal(&status)` |
| `/proc/<pid>/stat`: state, parent, group, start | `sys::process::stat(Pid) -> Option<Stat>` (`Stat::zombie()`) |
| `/proc/<pid>/stat` start time only | `sys::process::start_time(u32)` (as before) |
| `/proc/<pid>/stat` + `/proc/stat` btime + `_SC_CLK_TCK` | `sys::process::started_at(Pid) -> Option<SystemTime>` (`.as_secs()` floors as before) |
| listing `/proc` for pids | `sys::process::list()` |
| `/proc/<pid>/task/*/children` | `sys::process::children(Pid)` |
| `/proc/<pid>/cmdline` raw | `sys::process::cmdline(Pid)` (NUL-ended args, as before) or `args(Pid)` |
| `/proc/<pid>/environ` raw | `sys::process::environ(Pid)`, or `env(Pid)` as pairs (`OsStringExt` goes) |
| `/proc/<pid>/cwd`, `/exe`, `/comm` | `sys::process::{cwd, exe, name}(Pid)` (`name` has no newline) |
| `/proc/<pid>/fd` links | `sys::process::open_files(Pid)`, `holds_open(Pid, path)` |
| `/proc/<pid>/cgroup` has `/<unit>.service` | `sys::service::in_unit(Pid, unit)` |
| `/proc/self/exe` metadata (the binary as started) | `sys::process::own_binary()` (not `current_exe`: that is the file on disk now) |
| `/proc/self/exe` as a path to run | `std::env::current_exe()` |
| `/proc/stat` btime | `sys::host::boot_time()` |
| `_SC_CLK_TCK` | `sys::host::clock_ticks()` |
| `/proc/loadavg` | `sys::host::load()` |
| `/proc/sys/kernel/hostname` | `sys::host::hostname()` (trimmed, none when empty) |
| `/proc/sys/kernel/random/uuid` | `sys::host::random_id()` (trimmed) |
| `localtime_r` | `sys::clock::Local::at(secs)` / `Local::now()`: `year` in full, `month` 1–12, `weekday`, `yearday` |
| `mktime` | `Local { … }.secs()`; fields out of range move on (day 32) |
| `flock(LOCK_EX \| LOCK_NB)` | `sys::lock::exclusive_now(&file)` |
| `flock(LOCK_SH \| LOCK_NB)` | `sys::lock::shared_now(&file)` |
| "is that lock file locked" | `sys::lock::is_held(path)` |
| `$HOME` | `sys::dirs::home()` (`crate::home_dir` may stay) |
| `XDG_CONFIG_HOME` / `~/.config` | `sys::dirs::config()` |
| `XDG_DATA_HOME` / `~/.local/share` | `sys::dirs::data()` |
| `XDG_STATE_HOME` / `~/.local/state` | `sys::dirs::state()` |
| `XDG_CACHE_HOME` / `~/.cache` | `sys::dirs::cache()` |
| `XDG_RUNTIME_DIR` | `sys::dirs::runtime()`; `.unwrap_or(temp_dir)` is `runtime_or_temp()` |
| `XDG_CONFIG_DIRS`, `XDG_DATA_DIRS` | `sys::dirs::config_dirs()`, `data_dirs()` |
| `XDG_CURRENT_DESKTOP` | `sys::dirs::desktop_names()` |
| a variable's name in a message or an env lookup (`env("XDG_DATA_HOME")`) | `sys::dirs::{CONFIG_VAR, DATA_VAR, STATE_VAR, RUNTIME_VAR}` |
| `/tmp` for X sockets | `sys::dirs::x_display_dir()` |
| `std::os::unix::fs::symlink` | `sys::fs::link(target, link)` |
| `mode() & 0o111 != 0` | `sys::fs::is_executable(&meta)` |
| `mode() & 0o100 != 0` | `sys::fs::owner_can_run(&meta)` |
| `set_permissions(… 0o755)` | `sys::fs::make_executable(path)` |
| `set_permissions(… 0o700 / 0o600)` | `sys::fs::make_private(path)` (folder 0700, file 0600) |
| `DirBuilder…mode(0o700)` recursive | `sys::fs::create_private_dir(path)` |
| `OpenOptions…mode(0o600)` | `sys::fs::private(&mut options)` |
| `(meta.dev(), meta.ino())` | `sys::fs::FileId::of(&meta)` |
| `meta.ino()` alone | `FileId::of(&meta).inode()` |
| `meta.mtime()`, `mtime_nsec()` | std `meta.modified()` |
| `meta.nlink()` | `sys::fs::links(&meta)` |
| `fchown` keeping the owner, `EPERM` ignored | `sys::fs::keep_owner(&file, &meta)` |
| `cp -a --reflink=auto` args | `sys::fs::COPY_PROGRAM`, `sys::fs::CLONE_COPY` |
| `OsStrExt::as_bytes` on a path | std `as_encoded_bytes()` |
| `OsStr::from_bytes(line)` | `sys::fs::path_from_bytes(line)` |
| `UnixStream` | `sys::ipc::Stream` (`connect`, `pair`, `try_clone`, timeouts, `set_nonblocking`, `shutdown`, `Read`/`Write` for it and `&Stream`, `AsFd`) |
| `UnixListener` | `sys::ipc::Listener` (`bind`, `accept`, `incoming`, `set_nonblocking`, `try_clone`, `AsFd`) |
| `UnixDatagram` | `sys::ipc::Datagram` (`bind`, `unbound`, `pair`, `send_to`, `send`, `recv`, `set_nonblocking`, `set_read_timeout`, `AsFd`) |
| `libc::poll` on sockets or pipes | `sys::tty::wait_readable(&[&a, &b], timeout) -> Vec<bool>` (anything `AsFd`) |
| termios raw mode on stdin, restored after | `sys::tty::Raw::stdin()` (put back when dropped) |
| `TIOCGWINSZ` | `sys::tty::size()` |
| `stdout().as_fd().try_clone_to_owned()` | `sys::tty::stdout_file()` |
| inotify on a folder | `sys::watch::FolderWatch::{new, drain}` (`AsFd` for the event loop) |
| `systemctl --user <verb> <unit>` | `sys::service::user_unit(verb, unit)` (same error words) |
| `systemd-run` in a capped slice | `sys::service::capped(program, slice, memory_high, what)` |
| `"pasta"`, `"unshare"`, `"nsenter"` tool list | `sys::isolate::TOOLS`; `PROXY`, `ENTER` for the names |
| `nsenter --user --net --preserve-credentials -t <pid> --` | `sys::isolate::enter(pid)` (a `Command`), `enter_args(pid)`, `enter_line(pid)` |
| `"xdg-open"` | `sys::open::PROGRAM`, `sys::open::command(target)` |
| `"sudo"` in a line gerdr runs | `sys::elevate::PROGRAM` |
| `ssh` over a master | `sys::remote::over_master` (still re-exported as `machines::over_master`) |

## Per group

**A** (`feature/`, `features/`)
- `sandbox_run.rs`: `listening_of` reads `/proc/<pid>/net/tcp*` → `sys::net::listening(Pid)`. `Proc::kill` → `process::signal`. `start_of` → `process::stat` (`None` for a zombie, as before). `same(&run.pasta, "pasta")` is the `@pasta` section of `there_script`: use `isolate::PROXY` on both sides, or another label. `wait_loopback` → `isolate::ENTER` and `enter_args`. The container `cp` and the host `cp` take `fs::CLONE_COPY`. `write_script`'s mode check → `fs::owner_can_run`, `Host::write_script` → `fs::make_executable`.
- `setup.rs`: `shell_until` → `shell::line`, `process::new_group`, `exit_signal`, `signal_group(…, Signal::Kill)`; `repoint`'s `as_bytes` → `as_encoded_bytes`.
- `verify.rs`: the `Files` trait's `signal: i32` becomes `Signal` (its test fake too); `kill_group_of` → `group_of_pid`; `members` → `process::list`, `stat`, `environ`, `cmdline`, `exists`; `booted` → `host::boot_time`.

**B** (`panes/`)
- `herdr.rs` keeps `XDG_CONFIG_HOME` for herdr (by design): after the rest goes, its line in `allowed.txt` keeps only that reason (wave 2 rewrites it). `runs_grok` → `process::cwd`, `exe`.
- `keep.rs`: `server_runs` → `lock::is_held`.
- `launch.rs`: `lineage` → `process::stat(…).parent`; `with_profile_of` → `process::cmdline`; the sandbox line → `isolate::enter_line`.
- `profile_import.rs`: `started` → `process::started_at`; `close` → `process::cmdline`, `env`, `cwd`, `signal`; `alive` → `process::stat`; `stamp` → `clock::Local::now`.
- `control.rs`: `Phase` maps to `Signal`.

**C** (`machines/`, `flow/`, `phone/`)
- `flow/mod.rs`: `build()` → `process::own_binary()`; the daemon lock → `lock::exclusive_now`.
- `machines/checks.rs`: `signal_name` → `Signal::name`.
- `machines/mod.rs`: `NoRuntime`'s words name `dirs::RUNTIME_VAR`; `create_private_dir` → `fs::create_private_dir`.
- `phone/sandbox_lan.rs`: `isolate::enter(holder).args(["bash", "-c"])`.
- `machines/remote_sandbox.rs` and `phone/sandbox_lan.rs` import `sys::net as port_holder`: use `sys::net` by its name.

**D** (`agents/`, `chat/`, `ai_work/`)
- `acp/host.rs`: `Screen::saved` becomes `Option<tty::Raw>` (`close` drops it); `raw_mode`, `size` go.
- `chat/tail.rs`: `run_in` → `process::started_at`; `moves`, `procs`, `tree`, `holds` → `process::{name, cwd, list, stat, open_files}`; the `(dev, ino)` pair → `fs::FileId`.
- `agents/pause.rs`: `children` → `process::children`.
- `common/files.rs`: `Stamp` from `FileId` and `modified()`.

**E** (`projects/`, `git/`, `inbox/`, `github/`, `text/`)
- `projects/mod.rs` keeps `"sudo"` (the deny list, by design): its line keeps only that reason after the rest goes.
- `projects/services/watch.rs`: `wait` → `tty::wait_readable` (the doorbells are `AsFd`).
- `git/repos/diff_edit.rs`: `write_whole` → `fs::links`, `fs::private`, `fs::keep_owner`.

**F** (`main.rs`, `config.rs`, `handlers.rs`, `chrome/`, `ui/`, `nav/`)
- `main.rs`: `process_exists` → `can_signal`; `group_alive` → `group_exists`; `group_of` → `group_of_pid`; the help text names `dirs::CONFIG_VAR` and `STATE_VAR`; `state_dir` → `dirs::state`; `extend_path`'s mise folder → `dirs::data`.
- `config.rs`: `config_file` → `dirs::config`.
- `handlers.rs` is frontend: it stays.

## Folders: one change to know

`sys::dirs` ignores a relative `XDG_*` value, as the XDG spec says. Some readers took one as it was (`github/ci.rs`, `main.rs`'s mise folder, `panes/prepare.rs`), and `opencode/stats.rs` gave no folder without a home where `dirs::cache()` gives a relative one. Say so in your report where a caller changes that way.
