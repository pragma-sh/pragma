//! The agents as a native menu, for Linux.

use pragma_constants::{AgentStatus, AgentTrayItem, CONSTANTS};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Manager};

use super::{open_target, AgentTray};

const OPEN_APP_ID: &str = "agent-tray.open-app";
/// Followed by the agent's tab id.
const OPEN_AGENT_PREFIX: &str = "agent-tray.open-agent:";

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Entry {
    /// Text that cannot be chosen: a section title or the empty state.
    Label(String),
    /// Something to choose.
    Action {
        id: String,
        text: String,
    },
    Separator,
}

/// The menu's lines: each section with agents, then "Open Pragma".
pub(super) fn entries(items: &[AgentTrayItem]) -> Vec<Entry> {
    let config = &CONSTANTS.agent_tray;
    let mut entries = Vec::new();
    for section in &config.sections {
        let mut agents = items
            .iter()
            .filter(|item| item.status == section.status)
            .peekable();
        if agents.peek().is_none() {
            continue;
        }
        entries.push(Entry::Label(section.title.to_string()));
        entries.extend(agents.map(|item| Entry::Action {
            id: format!("{OPEN_AGENT_PREFIX}{}", item.target.tab_id),
            text: line(item),
        }));
        entries.push(Entry::Separator);
    }
    if entries.is_empty() {
        entries.push(Entry::Label(config.empty_text.to_string()));
        entries.push(Entry::Separator);
    }
    entries.push(Entry::Action {
        id: OPEN_APP_ID.to_string(),
        text: config.open_app_title.to_string(),
    });
    entries
}

/// "🔴 pragma / main — Codex · Needs input".
fn line(item: &AgentTrayItem) -> String {
    format!(
        "{} {} / {} — {} · {}",
        status_dot(item.status),
        item.project_name,
        item.worktree_name,
        item.agent_name,
        item.label
    )
}

/// The sidebar's status dot, as the only colour a native menu label can carry.
fn status_dot(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Attention => "🔴",
        AgentStatus::Running => "🟡",
        AgentStatus::Done => "🟢",
        AgentStatus::Cleared => "⚪",
    }
}

pub(super) fn build(app: &AppHandle, entries: &[Entry]) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for entry in entries {
        match entry {
            Entry::Label(text) => {
                menu.append(&MenuItem::new(app, escape(text), false, None::<&str>)?)?;
            }
            Entry::Action { id, text } => {
                menu.append(&MenuItem::with_id(
                    app,
                    id,
                    escape(text),
                    true,
                    None::<&str>,
                )?)?;
            }
            Entry::Separator => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(menu)
}

/// A lone `&` marks a mnemonic; branch names may contain one.
fn escape(text: &str) -> String {
    text.replace('&', "&&")
}

/// Handles a chosen item. Every menu in the app reports here, so ids that are
/// not the tray's are ignored.
pub(super) fn on_event(app: &AppHandle, id: &str) {
    if id == OPEN_APP_ID {
        open_target(app, None);
        return;
    }
    let Some(tab) = id.strip_prefix(OPEN_AGENT_PREFIX) else {
        return;
    };
    let target = app
        .state::<AgentTray>()
        .items()
        .into_iter()
        .find(|item| item.target.tab_id == tab)
        .map(|item| item.target);
    open_target(app, target);
}

#[cfg(test)]
mod tests {
    use super::super::tests::item;
    use super::*;

    fn labels(entries: &[Entry]) -> Vec<&str> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Label(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn sections_run_from_most_to_least_urgent() {
        let entries = entries(&[
            item("run", AgentStatus::Running),
            item("done", AgentStatus::Done),
            item("ask", AgentStatus::Attention),
        ]);
        assert_eq!(
            labels(&entries),
            ["Needs attention", "Waiting for review", "Running"]
        );
        assert_eq!(
            entries[1],
            Entry::Action {
                id: format!("{OPEN_AGENT_PREFIX}ask"),
                text: "🔴 pragma / main — Codex · Working".into(),
            }
        );
    }

    #[test]
    fn an_idle_app_still_offers_to_open_pragma() {
        let entries = entries(&[]);
        assert_eq!(labels(&entries), [CONSTANTS.agent_tray.empty_text.as_str()]);
        assert!(matches!(entries.last(), Some(Entry::Action { id, .. }) if id == OPEN_APP_ID));
    }

    #[test]
    fn ampersands_are_not_mnemonics() {
        assert_eq!(escape("fix-a&b"), "fix-a&&b");
    }
}
