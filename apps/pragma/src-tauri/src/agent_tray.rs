//! The menu bar / system tray icon listing running agents, plus the macOS dock
//! badge counting the ones that wait for the user.
//!
//! The main window owns agent state (status, names, System 1 progress), so it
//! publishes an [`AgentTraySnapshot`] through [`set_agent_tray`] whenever that
//! changes, and this module only presents it:
//!
//! - **macOS, Windows** — clicking the icon toggles a popover window
//!   ([`panel`]) that renders the sidebar's own agent rows.
//! - **Linux** — a native menu ([`menu`]). `AppIndicator` icons report neither
//!   clicks nor a position, so a popover cannot be anchored to them.
//!
//! The choice is made with `cfg!` rather than `#[cfg]`, so both presentations
//! compile, lint, and run their tests on every platform.

mod menu;
mod panel;

use std::sync::{Mutex, MutexGuard, PoisonError};

use pragma_constants::{AgentStatus, AgentTrayItem, AgentTraySnapshot, AgentTrayTarget, CONSTANTS};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Emitter, EventTarget, Manager, State};

use crate::mini_window::MAIN_WINDOW_LABEL;

pub use panel::on_focus_lost;

const TRAY_ID: &str = "agent-tray";

/// Whether this platform presents the agents as a native menu.
const USES_MENU: bool = cfg!(target_os = "linux");

/// The published agents and the presentation state built from them.
#[derive(Default)]
pub struct AgentTray(Mutex<TrayState>);

#[derive(Default)]
struct TrayState {
    items: Vec<AgentTrayItem>,
    menu: Vec<menu::Entry>,
    panel: panel::PanelState,
}

impl AgentTray {
    /// The state holds no invariant a panicking holder could break halfway.
    fn lock(&self) -> MutexGuard<'_, TrayState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn items(&self) -> Vec<AgentTrayItem> {
        self.lock().items.clone()
    }
}

/// Creates the icon. A desktop that cannot host one is logged, never fatal.
pub fn install(app: &AppHandle) {
    app.manage(AgentTray::default());
    if !pragma_platform::tray::supported() {
        log::info!("no AppIndicator library is installed; the agent tray icon is unavailable");
        return;
    }
    if let Err(error) = build(app) {
        log::warn!("failed to create the agent tray icon: {error}");
    }
}

fn build(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id(TRAY_ID).tooltip(tooltip(&[]));
    if cfg!(target_os = "macos") {
        builder = builder
            .icon(tauri::include_image!("icons/tray-template.png"))
            .icon_as_template(true);
    } else if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    if USES_MENU {
        let entries = menu::entries(&[]);
        builder = builder
            .menu(&menu::build(app, &entries)?)
            .on_menu_event(|app, event| menu::on_event(app, event.id().as_ref()));
        app.state::<AgentTray>().lock().menu = entries;
    } else {
        builder = builder.on_tray_icon_event(|tray, event| {
            panel::on_tray_event(tray.app_handle(), &event);
        });
    }
    builder.build(app)?;
    Ok(())
}

/// Replaces the listed agents. Published by the main window.
#[tauri::command]
pub fn set_agent_tray(app: AppHandle, snapshot: AgentTraySnapshot) {
    apply(&app, snapshot);
}

/// The current agents, for a popover that has just loaded.
#[tauri::command]
pub fn agent_tray_snapshot(tray: State<'_, AgentTray>) -> AgentTraySnapshot {
    AgentTraySnapshot {
        items: tray.items(),
    }
}

/// Raises the main window, on the agent's tab when `target` names one.
#[tauri::command]
pub fn open_agent_tray_target(app: AppHandle, target: Option<AgentTrayTarget>) {
    open_target(&app, target);
}

/// Fits the popover to its content; the first call after opening shows it.
#[tauri::command]
pub fn set_agent_tray_height(app: AppHandle, height: f64) {
    panel::set_height(&app, height);
}

/// Dismisses the popover.
#[tauri::command]
pub fn hide_agent_tray(app: AppHandle) {
    panel::hide(&app);
}

/// Follows a closed window: the agents go with the main window that published
/// them, and a hidden popover must not keep an app without windows running.
pub fn on_window_destroyed(app: &AppHandle, label: &str) {
    if label == MAIN_WINDOW_LABEL {
        apply(app, AgentTraySnapshot { items: Vec::new() });
    }
    let popover = CONSTANTS.agent_tray.window_label.as_str();
    if label != popover
        && app
            .webview_windows()
            .keys()
            .all(|open| open == popover || open == label)
    {
        panel::destroy(app);
    }
}

/// Dev bridge `/menu` id that clicks the icon, which jev cannot reach itself.
pub const DEV_CLICK_ID: &str = "agent-tray.click";

/// Toggles the popover at the icon's real position, as clicking it would.
pub fn dev_click(app: &AppHandle) -> bool {
    let rect = app
        .tray_by_id(TRAY_ID)
        .and_then(|icon| icon.rect().ok().flatten());
    if let Some(rect) = &rect {
        panel::toggle(app, rect);
    }
    rect.is_some()
}

fn apply(app: &AppHandle, snapshot: AgentTraySnapshot) {
    let tray = app.state::<AgentTray>();
    tray.lock().items.clone_from(&snapshot.items);
    let waiting = attention_count(&snapshot.items);
    set_dock_badge(app, waiting);
    if let Some(icon) = app.tray_by_id(TRAY_ID) {
        if let Err(error) = refresh_icon(app, &icon, &snapshot.items, waiting) {
            log::warn!("failed to update the agent tray icon: {error}");
        }
    }
    let _ = app.emit_to(
        EventTarget::webview_window(CONSTANTS.agent_tray.window_label.as_str()),
        CONSTANTS.agent_tray.snapshot_event.as_str(),
        snapshot,
    );
}

fn refresh_icon(
    app: &AppHandle,
    icon: &TrayIcon,
    items: &[AgentTrayItem],
    waiting: usize,
) -> tauri::Result<()> {
    icon.set_tooltip(Some(tooltip(items)))?;
    // An empty title, not `None`: Linux and macOS both clear the text with it.
    icon.set_title(Some(count_label(waiting).unwrap_or_default()))?;
    if USES_MENU {
        let entries = menu::entries(items);
        // Replacing the menu closes one the user has open, so do it only when
        // a line actually reads differently.
        let changed = app.state::<AgentTray>().lock().menu != entries;
        if changed {
            icon.set_menu(Some(menu::build(app, &entries)?))?;
            app.state::<AgentTray>().lock().menu = entries;
        }
    }
    Ok(())
}

/// Puts the number of agents waiting for the user on the macOS dock icon.
fn set_dock_badge(app: &AppHandle, waiting: usize) {
    if !cfg!(target_os = "macos") {
        return;
    }
    // The badge is app-wide; any window can carry the request.
    let Some(window) = app.webview_windows().into_values().next() else {
        return;
    };
    let count = i64::try_from(waiting).ok().filter(|count| *count > 0);
    if let Err(error) = window.set_badge_count(count) {
        log::warn!("failed to set the dock badge: {error}");
    }
}

fn open_target(app: &AppHandle, target: Option<AgentTrayTarget>) {
    panel::hide(app);
    crate::focus_main_window(app);
    if let Some(target) = target {
        let _ = app.emit_to(
            EventTarget::webview_window(MAIN_WINDOW_LABEL),
            CONSTANTS.agent_tray.open_event.as_str(),
            target,
        );
    }
}

/// Agents blocked on the user: the ones the dock badge counts.
fn attention_count(items: &[AgentTrayItem]) -> usize {
    count_status(items, AgentStatus::Attention)
}

fn count_status(items: &[AgentTrayItem], status: AgentStatus) -> usize {
    items.iter().filter(|item| item.status == status).count()
}

fn count_label(count: usize) -> Option<String> {
    (count > 0).then(|| count.to_string())
}

/// "Needs attention: 2 · Running: 1", or the empty text.
fn tooltip(items: &[AgentTrayItem]) -> String {
    let counts: Vec<String> = CONSTANTS
        .agent_tray
        .sections
        .iter()
        .filter_map(|section| {
            count_label(count_status(items, section.status))
                .map(|count| format!("{}: {count}", section.title.as_str()))
        })
        .collect();
    if counts.is_empty() {
        CONSTANTS.agent_tray.empty_text.to_string()
    } else {
        counts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn item(tab: &str, status: AgentStatus) -> AgentTrayItem {
        serde_json::from_value(serde_json::json!({
            "target": { "projectId": "p", "worktreeId": "w", "tabId": tab },
            "agent": "codex",
            "agentName": "Codex",
            "projectName": "pragma",
            "worktreeName": "main",
            "status": status,
            "label": "Working",
            "progress": 0.5,
        }))
        .unwrap()
    }

    #[test]
    fn only_agents_waiting_for_the_user_are_counted() {
        let items = [
            item("a", AgentStatus::Attention),
            item("b", AgentStatus::Done),
            item("c", AgentStatus::Running),
        ];
        assert_eq!(attention_count(&items), 1);
        assert_eq!(count_label(attention_count(&items)), Some("1".into()));
        assert_eq!(count_label(0), None);
    }

    #[test]
    fn tooltip_counts_each_section_in_order() {
        let items = [
            item("a", AgentStatus::Running),
            item("b", AgentStatus::Attention),
            item("c", AgentStatus::Running),
        ];
        assert_eq!(tooltip(&items), "Needs attention: 1 · Running: 2");
        assert_eq!(tooltip(&[]), CONSTANTS.agent_tray.empty_text.as_str());
    }

    #[test]
    fn the_popover_window_has_a_capability() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        assert!(capability["windows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|window| window == CONSTANTS.agent_tray.window_label.as_str()));
    }
}
