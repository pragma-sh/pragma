//! Which TCP ports a given set of processes is listening on.
//!
//! The server attributes listening ports to terminal tabs, polled every couple
//! of seconds while a window is visible. The question is always scoped — "what
//! do *these* processes listen on" — and the scope is part of the contract,
//! not an optimisation:
//!
//! **macOS must never inspect a process that still holds inherited copies of
//! the caller's own sockets.** Reading a descriptor's socket details
//! (`proc_pidfdinfo`) from one process at the instant another closes that
//! descriptor — which every child does to its inherited copies on `exec` —
//! makes the kernel fail the *original* owner's blocked call on the shared
//! socket: a `read` returns `EBADF`, an `accept` returns `ECONNABORTED` and
//! the listener stays dead. A machine-wide scan walks the server's own
//! just-forked children every time it runs, and that is what crashed
//! `pragma-server` (a panicking signal watcher) and broke its listening socket
//! (#221, #225). So this seam takes the pids to inspect, and the caller leaves
//! out its own children that have not finished `exec`.
//!
//! **macOS** asks `lsof`, restricted with `-p` to the requested pids. There is
//! no safe binding that reads one process's sockets (the port sits in a C
//! union), and `netstat2` can only scan every process.
//!
//! **Linux and Windows** have no such hazard — `/proc` and the IP helper table
//! are read without touching another process's descriptors — so they keep
//! `netstat2`'s native snapshot and filter it to the requested pids.

use std::collections::HashSet;

/// One listening TCP socket and a process holding it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TcpListener {
    /// Local port the socket listens on.
    pub port: u16,
    /// A process with the socket open. A socket shared by several processes
    /// yields one entry per process.
    pub pid: u32,
}

/// Lists the TCP sockets in the listening state held by any of `pids`.
///
/// Processes outside `pids` are not inspected at all on macOS; see the module
/// docs for why that matters. An empty set is answered without looking.
///
/// # Errors
///
/// Fails if the platform's socket table cannot be read.
pub fn tcp_listeners(pids: &[u32]) -> Result<Vec<TcpListener>, String> {
    if pids.is_empty() {
        return Ok(Vec::new());
    }
    imp::tcp_listeners(&pids.iter().copied().collect::<HashSet<u32>>())
}

#[cfg(target_os = "macos")]
mod imp {
    use std::collections::HashSet;
    use std::process::Stdio;

    use super::TcpListener;

    /// Absolute, because the server's `PATH` is whatever launched it.
    const LSOF: &str = "/usr/sbin/lsof";

    pub(super) fn tcp_listeners(pids: &HashSet<u32>) -> Result<Vec<TcpListener>, String> {
        let mut selected: Vec<String> = pids.iter().map(u32::to_string).collect();
        selected.sort_unstable();
        // `-a` ANDs the selections; `-n`/`-P` skip name and service lookups;
        // `-F pn` prints machine-readable `p<pid>` and `n<address>` lines.
        let output = crate::process::command(LSOF)
            .args(["-nP", "-a", "-iTCP", "-sTCP:LISTEN", "-F", "pn", "-p"])
            .arg(selected.join(","))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|error| format!("failed to inspect listening ports: {error}"))?;
        // `lsof` exits non-zero when nothing matched or a pid has gone, which
        // are ordinary answers here; whatever it printed is still valid.
        Ok(parse(&String::from_utf8_lossy(&output.stdout), pids))
    }

    /// Reads `lsof -F pn` output: a `p<pid>` line opens a process, and each
    /// `n<host>:<port>` line under it is one of its listening sockets.
    pub(super) fn parse(output: &str, pids: &HashSet<u32>) -> Vec<TcpListener> {
        let mut listeners = Vec::new();
        let mut current = None;
        for line in output.lines() {
            if let Some(pid) = line.strip_prefix('p') {
                current = pid.parse::<u32>().ok().filter(|pid| pids.contains(pid));
            } else if let (Some(pid), Some(name)) = (current, line.strip_prefix('n')) {
                let port = name
                    .rsplit_once(':')
                    .and_then(|(_, port)| port.parse::<u16>().ok());
                if let Some(port) = port {
                    listeners.push(TcpListener { port, pid });
                }
            }
        }
        listeners
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::collections::HashSet;

    use netstat2::{
        iterate_sockets_info, AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState,
    };

    use super::TcpListener;

    pub(super) fn tcp_listeners(pids: &HashSet<u32>) -> Result<Vec<TcpListener>, String> {
        let sockets = iterate_sockets_info(
            AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6,
            ProtocolFlags::TCP,
        )
        .map_err(|error| format!("failed to inspect listening ports: {error}"))?;
        let mut listeners = Vec::new();
        for socket in sockets.filter_map(Result::ok) {
            let ProtocolSocketInfo::Tcp(tcp) = &socket.protocol_socket_info else {
                continue;
            };
            if tcp.state != TcpState::Listen {
                continue;
            }
            let port = tcp.local_port;
            listeners.extend(
                socket
                    .associated_pids
                    .iter()
                    .filter(|pid| pids.contains(pid))
                    .map(|&pid| TcpListener { port, pid }),
            );
        }
        Ok(listeners)
    }
}

#[cfg(test)]
mod tests {
    use super::{tcp_listeners, TcpListener};

    #[test]
    fn an_empty_selection_inspects_nothing() {
        assert_eq!(tcp_listeners(&[]), Ok(Vec::new()));
    }

    #[test]
    fn finds_a_listener_held_by_a_selected_process() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = socket.local_addr().expect("local address").port();
        let pid = std::process::id();

        let listeners = tcp_listeners(&[pid]).expect("inspect");

        assert!(
            listeners.contains(&TcpListener { port, pid }),
            "{port} missing from {listeners:?}"
        );
    }

    #[test]
    fn ignores_listeners_of_processes_that_were_not_selected() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = socket.local_addr().expect("local address").port();
        // Pid 1 exists everywhere and never holds this test's socket.
        let listeners = tcp_listeners(&[1]).expect("inspect");

        assert!(listeners.iter().all(|listener| listener.port != port));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn parses_lsof_field_output() {
        let output = "p101\nf23\nn*:3000\nf24\nn127.0.0.1:5173\nf25\nn[::1]:8080\n\
                      p999\nf4\nn*:1420\np102\nf7\nn*:not-a-port\n";
        let pids = std::collections::HashSet::from([101, 102]);

        assert_eq!(
            super::imp::parse(output, &pids),
            vec![
                TcpListener {
                    port: 3000,
                    pid: 101
                },
                TcpListener {
                    port: 5173,
                    pid: 101
                },
                TcpListener {
                    port: 8080,
                    pid: 101
                },
            ]
        );
    }
}
