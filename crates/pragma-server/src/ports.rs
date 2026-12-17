use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroU64;

use pragma_constants::OpenPort;
use pragma_platform::listeners::{tcp_listeners, TcpListener};
use pragma_platform::process::ProcessEntry as ProcessInfo;

#[derive(Clone, Debug)]
pub struct SessionOwner {
    pub tab_id: String,
    pub worktree_id: String,
    pub root_pid: u32,
}

#[derive(Clone, Debug)]
struct ListeningSocket {
    port: u16,
    pids: Vec<u32>,
}

/// Lists TCP listeners owned by a live terminal shell or one of its descendants.
/// Unattributed host processes are deliberately omitted — and never inspected:
/// see [`inspectable_pids`].
pub fn list_open_ports(owners: &[SessionOwner]) -> Result<Vec<OpenPort>, String> {
    if owners.is_empty() {
        return Ok(Vec::new());
    }
    let processes = list_processes()?;
    let pids: Vec<u32> = inspectable_pids(owners, &processes, std::process::id())
        .into_iter()
        .collect();
    let sockets = group_by_port(&tcp_listeners(&pids)?);
    Ok(assign_ports(owners, &processes, &sockets))
}

fn list_processes() -> Result<HashMap<u32, ProcessInfo>, String> {
    pragma_platform::process::list_processes()
}

/// The processes whose sockets may be read: every session shell and its
/// descendants, minus any child of this server that has not finished `exec`.
///
/// On macOS, reading the sockets of a process that still holds inherited
/// copies of ours can fail our own blocked `read`/`accept` on them (see
/// `pragma_platform::listeners`). Only a direct child still running our image
/// holds such copies — a PTY child between `fork` and `exec` — and it cannot
/// be listening on anything yet, so leaving it out loses nothing. The server's
/// other children (git, sidecars) are never descendants of a session shell.
fn inspectable_pids(
    owners: &[SessionOwner],
    processes: &HashMap<u32, ProcessInfo>,
    server_pid: u32,
) -> HashSet<u32> {
    let server_name = processes.get(&server_pid).map(|process| &process.name);
    processes
        .iter()
        .filter(|(_, process)| {
            process.parent_pid != server_pid || Some(&process.name) != server_name
        })
        .map(|(&pid, _)| pid)
        .filter(|&pid| {
            owners
                .iter()
                .any(|owner| is_descendant_of(pid, owner.root_pid, processes))
        })
        .collect()
}

fn group_by_port(listeners: &[TcpListener]) -> Vec<ListeningSocket> {
    let mut by_port: BTreeMap<u16, Vec<u32>> = BTreeMap::new();
    for listener in listeners {
        by_port.entry(listener.port).or_default().push(listener.pid);
    }
    by_port
        .into_iter()
        .map(|(port, pids)| ListeningSocket { port, pids })
        .collect()
}

fn assign_ports(
    owners: &[SessionOwner],
    processes: &HashMap<u32, ProcessInfo>,
    sockets: &[ListeningSocket],
) -> Vec<OpenPort> {
    let mut seen = HashSet::new();
    let mut ports = Vec::new();
    for socket in sockets {
        for pid in &socket.pids {
            let (Some(port), Some(pid_value)) = (
                NonZeroU64::new(u64::from(socket.port)),
                NonZeroU64::new(u64::from(*pid)),
            ) else {
                continue;
            };
            let Some(owner) = owners
                .iter()
                .find(|owner| is_descendant_of(*pid, owner.root_pid, processes))
            else {
                continue;
            };
            if !seen.insert((socket.port, owner.tab_id.clone())) {
                continue;
            }
            let process = processes
                .get(pid)
                .map_or_else(|| "unknown".to_string(), |process| process.name.clone());
            ports.push(OpenPort {
                port,
                process,
                pid: pid_value,
                tab_id: owner.tab_id.clone(),
                worktree_id: owner.worktree_id.clone(),
            });
        }
    }
    ports.sort_by(|left, right| {
        (&left.worktree_id, left.port, &left.tab_id, left.pid).cmp(&(
            &right.worktree_id,
            right.port,
            &right.tab_id,
            right.pid,
        ))
    });
    ports
}

fn is_descendant_of(pid: u32, root_pid: u32, processes: &HashMap<u32, ProcessInfo>) -> bool {
    let mut current = pid;
    let mut visited = HashSet::new();
    while visited.insert(current) {
        if current == root_pid {
            return true;
        }
        let Some(process) = processes.get(&current) else {
            return false;
        };
        if process.parent_pid == 0 || process.parent_pid == current {
            return false;
        }
        current = process.parent_pid;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assigns_only_descendant_listeners_to_tabs() {
        let owners = vec![SessionOwner {
            tab_id: "tab-1".to_string(),
            worktree_id: "worktree-1".to_string(),
            root_pid: 100,
        }];
        let processes = HashMap::from([
            (
                100,
                ProcessInfo {
                    parent_pid: 1,
                    name: "zsh".to_string(),
                },
            ),
            (
                101,
                ProcessInfo {
                    parent_pid: 100,
                    name: "bun".to_string(),
                },
            ),
            (
                999,
                ProcessInfo {
                    parent_pid: 1,
                    name: "internal-service".to_string(),
                },
            ),
        ]);
        let sockets = vec![
            ListeningSocket {
                port: 3000,
                pids: vec![101],
            },
            ListeningSocket {
                port: 1420,
                pids: vec![999],
            },
        ];

        let ports = assign_ports(&owners, &processes, &sockets);

        assert_eq!(ports.len(), 1);
        assert_eq!(ports[0].port.get(), 3000);
        assert_eq!(ports[0].process, "bun");
        assert_eq!(ports[0].tab_id, "tab-1");
    }

    #[test]
    fn deduplicates_ipv4_and_ipv6_listener_rows() {
        let owners = vec![SessionOwner {
            tab_id: "tab-1".to_string(),
            worktree_id: "worktree-1".to_string(),
            root_pid: 100,
        }];
        let processes = HashMap::from([(
            100,
            ProcessInfo {
                parent_pid: 1,
                name: "node".to_string(),
            },
        )]);
        let sockets = vec![
            ListeningSocket {
                port: 3000,
                pids: vec![100],
            },
            ListeningSocket {
                port: 3000,
                pids: vec![100],
            },
        ];

        assert_eq!(assign_ports(&owners, &processes, &sockets).len(), 1);
    }
    fn process(parent_pid: u32, name: &str) -> ProcessInfo {
        ProcessInfo {
            parent_pid,
            name: name.to_string(),
        }
    }

    /// Reading the sockets of our own child before it has exec'd can break our
    /// own sockets on macOS, so such a child — and every process outside a
    /// session — is never handed to the inspector.
    #[test]
    fn inspects_only_session_processes_that_finished_exec() {
        const SERVER: u32 = 50;
        let owner = |tab: &str, root_pid| SessionOwner {
            tab_id: tab.to_string(),
            worktree_id: "worktree-1".to_string(),
            root_pid,
        };
        let owners = vec![owner("ready", 100), owner("forking", 200)];
        let processes = HashMap::from([
            (SERVER, process(1, "pragma-server")),
            // A session shell and what it started.
            (100, process(SERVER, "zsh")),
            (101, process(100, "bun")),
            // A user running the server binary inside a terminal is an
            // ordinary session process, not one of our pre-exec children.
            (102, process(100, "pragma-server")),
            // A PTY child still running our image: between fork and exec.
            (200, process(SERVER, "pragma-server")),
            // Our own helpers and unrelated host processes.
            (300, process(SERVER, "git")),
            (999, process(1, "postgres")),
        ]);

        let pids = inspectable_pids(&owners, &processes, SERVER);

        assert_eq!(pids, HashSet::from([100, 101, 102]));
    }

    #[test]
    fn groups_shared_listeners_by_port() {
        let sockets = group_by_port(&[
            TcpListener { port: 3000, pid: 7 },
            TcpListener { port: 80, pid: 9 },
            TcpListener { port: 3000, pid: 8 },
        ]);

        let grouped: Vec<_> = sockets
            .iter()
            .map(|socket| (socket.port, socket.pids.clone()))
            .collect();
        assert_eq!(grouped, vec![(80, vec![9]), (3000, vec![7, 8])]);
    }
}
