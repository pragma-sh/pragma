# `pragma-platform` — operating-system seams

Every place Pragma behaves differently on macOS, Linux, or Windows lives here. Nothing
else in the workspace should carry a `#[cfg(unix)]` for a platform _capability_.

## Why this crate exists

Before it, platform differences were `#[cfg(unix)]` blocks at the call sites, each with a
`#[cfg(not(unix))]` twin. Several of those twins silently did nothing — the GitHub OAuth
token was created `0600` on Unix and with `fs::write` and default inheritance on Windows.
Nothing failed; the guarantee just evaporated.

**The rule that follows: a platform difference is a missing implementation in one crate,
never a quietly-empty branch at a call site.** If you cannot implement a seam on a
target, return an `Err` that says so. Do not no-op.

## The seams

| Module        | Unix                                                                          | Windows                                                    |
| ------------- | ----------------------------------------------------------------------------- | ---------------------------------------------------------- |
| `desktop`     | Explicit app focus by pid through AppKit on macOS; unsupported on Linux       | `WScript.Shell.AppActivate`                                |
| `ipc`         | `std::os::unix::net`                                                          | `uds_windows` (`AF_UNIX`, Windows 10 1803+)                |
| `path`        | `std::fs::canonicalize`                                                       | …then strip the `\\?\` verbatim prefix                     |
| `perms`       | `chmod` `0600`/`0700`                                                         | `icacls /inheritance:r /grant:r <user>:(F)`                |
| `process`     | `sysinfo`, `kill`, `pkill`, `ps`; `signal-hook` terminal signals              | `sysinfo`, `taskkill`, `tasklist`; `ctrlc` console events  |
| `shell`       | `$SHELL`, else the constants default                                          | probe `pwsh.exe` then `powershell.exe`                     |
| `wsl`         | no distributions, ever                                                        | parse `wsl.exe --list --verbose`                           |
| `install`     | `hdiutil`/`ditto` swap; `pkexec` pkg                                          | NSIS `-setup.exe /S` via PowerShell helper                 |
| `power`       | `caffeinate` / `systemd-inhibit`                                              | PowerShell `SetThreadExecutionState`                       |
| `disk`        | `st_blocks * 512`; `(dev, ino)` dedup                                         | apparent `len()`; no link identity (stable `std` has none) |
| `tray`        | macOS: always available; Linux: an AppIndicator library in the linker cache   | always available                                           |
| `dock`        | macOS: `applicationDockMenu:` on tao's delegate; Linux: `.desktop` `Actions=` | jump-list tasks (`ICustomDestinationList`)                 |
| `descriptors` | count of `/dev/fd` entries (diagnostics for `EMFILE`)                         | `None`: no descriptor table or limit to report             |
| `signals`     | `signal-hook` flag + self-pipe wake-up for `SIGTERM`/`SIGINT`/`SIGHUP`        | `ctrlc` (Ctrl-C/Ctrl-Break, reported as `Interrupt`)       |
| `listeners`   | macOS: `lsof` restricted to the given pids; Linux: `netstat2`, filtered       | `netstat2` (IP helper table), filtered to the given pids   |

### `signals` and `listeners` — one macOS kernel race, two rules

On macOS, reading a descriptor's socket details from another process (`proc_pidfdinfo`:
`lsof`, Activity Monitor, a port scan) at the instant that process closes the descriptor
fails the **original owner's** blocked call on the shared socket. Every child does exactly
that to its inherited copies on `exec`, so a parent that spawns children can see a blocked
`read` return `EBADF` (a retry works) and a blocked `accept` return `ECONNABORTED` (the
listener stays dead; `pragma-server`'s `listener.rs` watchdog replaces it). It reproduces
in a few dozen spawns with a loop of `posix_spawn` beside a thread inspecting the children.

- **A blocked read on a long-lived descriptor must never be fatal.** `signal-hook`'s
  `Signals` iterator panics on any read error; under `panic = "abort"` that was the
  recurring `pragma-server` crash (`Bad file descriptor` on thread `termination-signals`).
  `signals` therefore keeps the signal in an atomic and treats its pipe as a wake-up
  only. Do not swap the iterator back in.
- **Never scan every process's sockets from a process that spawns children.** A
  machine-wide scan (`netstat2` on macOS) inspects the caller's own half-started
  children and triggers the race against itself. `listeners` takes the pids to inspect,
  and `pragma-server`'s `ports.rs` leaves out its own children that have not finished
  `exec`. Another program can still trigger it from outside, which is why the first rule
  and the listener watchdog both stay.

### `dock` — the only `unsafe` in the workspace

The icon menu has no safe binding on either platform that needs runtime code, so this is
the one module allowed `#[allow(unsafe_code)]` (the workspace lint is `deny`, not
`forbid`, for exactly this reason). Every block carries a `// SAFETY:` comment.

- **macOS**: tao owns the `NSApplicationDelegate` and does not implement
  `applicationDockMenu:`, so `install` adds it (and one action method its items target)
  with `class_addMethod`, which never replaces a method tao already defines. It must run
  on the main thread after the delegate exists — the desktop calls it on
  `RunEvent::Ready`. Selection calls the handler with the action's `arg`.
- **Windows**: the jump list's Tasks relaunch the exe with `arg`; the single-instance
  plugin forwards that argv to the running app. COM runs on a thread of its own so the
  apartment is ours rather than whatever the webview initialised.
- **Linux**: actions cannot be added at runtime. They are `Actions=` in the bundle's
  `.desktop` template (`apps/pragma/src-tauri/linux/pragma.desktop`, wired as
  `bundle.linux.{deb,rpm}.desktopTemplate`), so `install` returns
  `DockInstall::DesktopEntry` — an explicit answer, not a no-op. That template is a copy
  of tauri-bundler's default plus the action; keep it in step with upstream.

### `power` — a helper process, never FFI

`unsafe` is denied, so `SleepInhibitor` holds the OS request in a child process that
is killed on drop and also watches the spawning pid, so a crashed server cannot pin the
machine awake. Lid close: Linux inhibits `handle-lid-switch`; macOS cannot without root
(`pmset disablesleep`); Windows would mean rewriting the power plan's `LIDACTION`, which
we deliberately do not do.

### `path` — a canonical path git can read back

`std::fs::canonicalize` on Windows returns an extended-length path,
`\\?\C:\Users\dev\project`. That prefix is a Win32 API convention, not something other
programs parse: git reads it as the UNC path `//?/C:/…` and `git worktree add` dies with
`could not create leading directories … Invalid argument`. Pragma stores canonical
project roots and then hands them to git, so **every canonicalization goes through
`path::canonicalize`**, never `std`'s directly.

Two consequences that bite if you forget:

- A verbatim path never `starts_with` a plain one. Both sides of a containment check
  (`fs::resolve_in_worktree`) must use the same canonicalizer or the check rejects
  everything on Windows.
- Paths at or past `MAX_PATH` keep the prefix, because there it is what makes them
  openable at all.

### `process` — also the console-window seam

On Windows a _console_ program spawned from a GUI process gets its own console window. The
termination and liveness helpers here are console programs, and so is nearly everything
Pragma shells out to (`git`, `wsl.exe`, sidecars). Spawn through `process::command`, or
apply `process::hide_console` to a command you built yourself; `CREATE_NO_WINDOW` is
exported for spawners that cannot take a `std::process::Command` (tokio's has its own
`creation_flags`). The frequently-polled whole process table is the exception: it uses a
persistent `sysinfo::System` and refreshes only process identity metadata, so the two-second
open-port cadence does not spawn `ps` or PowerShell.

This is _not_ the same as `process::detach` (`CREATE_NEW_PROCESS_GROUP |
CREATE_NO_WINDOW`), used for children that must outlive the app — the server spawn in
`pragma-client` and the update helper in `install`. That additionally cuts the child loose
from this process's process group. A short-lived query must not do that, and
`DETACHED_PROCESS` must never be added (it makes Windows ignore `CREATE_NO_WINDOW`).

`signals::on_termination` is the opposite of `survive_terminal_signals`: it runs a
handler (log, then exit 128+n) on the first termination signal, for a server that wants
its death recorded. Never combine the two in one process.

`process::exit_signal` exposes a Unix child termination signal and returns `None` on Windows.
`process::survive_terminal_signals` keeps a supervisor alive through terminal cancellation
so it can report the child's real exit (`pragma-cli agent run` uses it). On Windows it
registers a safe `ctrlc` handler, which wraps `SetConsoleCtrlHandler` and catches both
Ctrl-C and Ctrl-Break. Control handlers are not inherited by children, and `ctrlc` does not
use the special `SetConsoleCtrlHandler(NULL, TRUE)` ignore flag — that flag **is**
inherited — so the agent's TUI still receives Ctrl-C. On Unix it registers
SIGINT/SIGTERM/SIGHUP through the same platform seam.

The Windows branch is **cross-compiled** (`cargo clippy --target x86_64-pc-windows-gnu`),
not exercised in a live Windows console. Keeping the wrapper alive is also separate from
classifying why the child ended: `std::process` exposes only `ExitStatus::code()` on
Windows, so a child that dies from Ctrl-C commonly reports `STATUS_CONTROL_C_EXIT`
(`0xC000013A`, which `ExitStatus::code()` returns as the `i32` `-1073741510`) and the
supervisor treats it as an ordinary code exit — journaled and reported as `ended`. A
host-forced kill that surfaces as code 1 is likewise indistinguishable from the child
exiting 1 on its own. Neither case is guessed at today. A safe helper in this module could
expose the control-C status constant for the supervisor to classify (that status is also
reachable by a program deliberately calling `ExitProcess(0xC000013A)`); a forced code 1
needs an out-of-band cause from the host, not a platform guess.

**A resolved `.cmd`/`.bat` runs through `cmd.exe /C`.** `npm`, `npx`, and the agent CLIs
installed from npm are batch shims on Windows, and `CreateProcess` cannot start one — it
only creates PE images. Rust’s `Command` invokes `cmd.exe` and quotes its command line; pass it the _resolved_ path (see
`pragma_core::process_env::command`), never a bare name, or the resolver hands back the
extensionless POSIX script npm writes beside the shim. That combination is what made the
official plugin installer report "npm not found" on Windows.

There is **no kill-by-name** helper. `kill_matching` used to back a "lock file has no
pid" fallback in `pragma-client` and took down every `pragma-server` on the machine —
other channels and other users included. Address a process by the pid its owner
recorded, confirmed with `is_running`; when that record cannot be read (Windows' mandatory
file locks), `find_by_environment` identifies one _launch_ by environment values only it
carries, never a program by name.

### `ipc` — why `AF_UNIX` and not named pipes

Windows named pipes have **no read timeout and no socket-style `shutdown`**. This codebase
depends on both: the server wakes a reader blocked on a socket by shutting that socket
down from another thread (`pragma-server/src/main.rs`, `gateway/http/response.rs`,
`src-tauri/src/pty.rs`). Emulating that over pipes means overlapped I/O plus `CancelIoEx`,
which needs `unsafe` — denied workspace-wide — for no behavioural gain on a
local-only transport. `AF_UNIX` keeps `set_read_timeout`, `try_clone`, `shutdown`, and
`pair` working identically, so call sites are the same on every platform.

Consequences worth knowing:

- Use `ipc::set_read_timeout` / `ipc::set_write_timeout` in native clients. On
  macOS, XNU rejects socket options with `EINVAL` once both directions have shut
  down, even while a complete reply is buffered. The helpers tolerate only that
  confirmed-disconnected case; reads still drain to EOF and writes still fail.
  Raw timeout errors must not discard an acknowledged RPC or trigger its retry.
- A Unix-domain address has a **108-byte limit**, on Windows too. `check_socket_path`
  turns an overrun into a readable error instead of an opaque `InvalidInput` from `bind`.
- There is no peer-credential API (no `SO_PEERCRED`). Nothing uses one today; gateway auth
  is token-based. If you ever need to authenticate the _connecting process_, this choice
  has to be revisited.
- Socket files must be spelled from `@pragma-sh/constants` (`ipc::socket_file_name()` and
  friends), never inline.
- **Never open, stat-follow, or `icacls` a socket on Windows.** An `AF_UNIX` socket there is
  a reparse point no filter handles, so `fs::metadata`, `icacls`, and any ordinary open fail
  with `ERROR_CANT_ACCESS_FILE` (1920), and `Path::exists` reports it as _absent_. That is
  #212: the post-bind owner-only step killed every fresh server, and the leftover socket
  then made each restart's bind fail with 10022. So `ipc::bind` makes the socket's
  **directory** owner-only _before_ binding (the socket inherits that ACL; Unix also
  `chmod`s the socket `0600`), and stale sockets are probed and cleared with
  `ipc::socket_entry_exists` / `ipc::remove_stale_socket` (`symlink_metadata` +
  `DeleteFileW`, neither of which follows the reparse point).
- **A socket needs a directory of its own.** Because binding restricts the parent, `bind`
  refuses the shared temporary directory; the SSH bridge socket lives in
  `<temp>/pragma-remote-<host>/daemon.sock` for that reason.

### `perms` — `icacls`, not the Win32 API

`unsafe_code = "deny"` is set workspace-wide and every Rust binding to the Windows
security APIs needs `unsafe`. `icacls` is the in-box tool for the job, and the call is
**checked** — a failure returns `Err` rather than leaving a secret readable.
`create_private_file` applies the restriction to the _empty_ file before returning the
handle, so contents are never briefly on disk under looser permissions.

`set_executable` is the one honest no-op: Windows decides executability by extension, so
there is no bit to set and nothing is lost.

### `shell` — PowerShell does not take `-l`

`-l` abbreviates `-Login` in PowerShell, which is an error on Windows. Passing it would
fail every terminal Pragma opens. Use `shell::resolve_launch`, which returns the program
_and_ its interactive arguments together — never hardcode `-l` at a call site. For
non-interactive commands, use `shell::default_shell` with `shell::command_args`; Windows
PowerShell takes `-Command`, `cmd.exe` takes `/C`, and POSIX shells take `-c`.

A session that names a shell world goes through `shell::resolve_profile_launch` instead,
which maps a `ShellProfile` to its launch: the native branch is `resolve_launch`, and the
WSL branch is `wsl.exe -d <distro>` (no `-d` at all for "whatever WSL calls default").
That launch deliberately sets no working directory of its own — `wsl.exe` translates the
Windows cwd it inherits into `/mnt/...`, so passing one as well would double-resolve it.
The native `terminal.shell` override is not applied to a WSL launch: it names a
Windows/Unix program path, and running e.g. `pwsh.exe` inside the distribution is not
what the user asked for.

**Off Windows, a WSL profile resolves to the native launch instead of `wsl.exe`.** The
profile is not a Windows-only value in practice: `.pragma/config.json` is checked in and
shared across machines, a spawn request carries its own backend, and
`platform.defaultBackend` is a shipped constant — so a macOS or Linux host does see one.
Building the command anyway fails the spawn with an opaque "program not found" and the
terminal simply never opens, which is why `profile_launch` takes the host's capability as
a parameter (both branches are then testable on every platform) and falls back to the
host's own shell, override included.

Note `stem()` splits on both `/` and `\` rather than deferring to `Path::file_stem`,
which only recognises the host's separator. A test caught this: a Windows PowerShell path
examined on a Unix CI runner came back whole and fell through to the POSIX branch.

### `wsl` — the same probe on both ends of the wire

`wsl::list_distros` is here rather than in `pragma-client` because `pragma-server` answers
the `wsl` RPC with it. The desktop app must ask _the host that owns a worktree_ what it
has installed: an SSH project's terminals run on the remote machine, so a local probe
hides that host's distributions and offers local ones it cannot launch. The parser is
plain string handling and the module compiles everywhere, reporting nothing where
`wsl.exe` is absent, so CI on Linux and macOS exercises it too.

### `install` — replacing the running app with a downloaded build

A restart update is finished by a detached helper that waits for the app's pid to exit,
because a running app cannot reliably replace and relaunch itself. Which path runs is
chosen by the **installer file** (`InstallerKind::from_path`), not by `cfg` — the update
check already picked this platform's asset — so every platform's plan is unit-tested on
every platform through the `Host` trait:

- **`.dmg` (macOS):** `hdiutil attach -nobrowse -readonly` into a scratch mount point,
  `ditto` the `.app` to a hidden sibling of the bundle the app actually runs from
  (`app_bundle_for_executable`, never a hard-coded `/Applications`), detach. That happens
  _before_ quitting so a failure is reported. After exit the helper renames old → `.previous`,
  staged → bundle (restoring on failure), and relaunches with `open`. Rename, not an
  in-place overwrite: overwriting a running signed Mach-O invalidates its code pages, and
  the old `pragma-server` is still running from that bundle.
- **`.exe` (Windows NSIS):** after exit, PowerShell runs the setup with `/S`; the
  `installer-hooks.nsh` hooks stop the sidecars. The MSI is never installed this way.
- **`.deb`/`.rpm` (Linux):** `pkexec apt-get install -y` / `dnf install -y` / `rpm -U`
  runs _before_ quitting (package managers replace by rename), so exit 126/127 — a
  dismissed or refused prompt — is reported as `Cancelled`. The helper only relaunches.

Anything that rules the in-place path out (`.msi`/`.AppImage`, not running from a bundle,
a read-only destination such as a mounted image or App Translocation, a missing `pkexec`)
is an `InstallFallback` and the caller opens the installer instead. Helper scripts take
every path through environment variables, never interpolation, so nothing needs quoting.
`tests/macos_install_fixture.rs` runs the real macOS path against throwaway bundles
(`--ignored`); the POSIX helper's swap and restore are unit-tested on every Unix.

## Adding a seam

`desktop::focus_app` is user navigation only. The desktop's compatibility path for
older computer-use daemons resolves the pid from a live session snapshot; it never
creates an agent session, takes a lease, or synthesizes input.

1. Add the module here with a real implementation for every target.
2. Put any tunable default in `@pragma-sh/constants` under `platform`, not in Rust.
3. Test the platform-independent core on every platform. Parsers for foreign-OS output
   (`parse_tasklist_image_name`, `parse_distros`) are plain
   string handling — write them so they compile and run everywhere, or CI on Linux and
   macOS will never exercise them.
4. Verify with `cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings`.
   The GNU target needs no Windows machine and is `cfg`-identical to MSVC.
