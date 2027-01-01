// Tauri command extraction requires owned IPC arguments and `State<T>` values.
#![allow(clippy::needless_pass_by_value)]

mod accounts;
mod agent_cli;
mod agent_events;
mod agent_notifications;
mod agent_sessions;
mod agent_sounds;
mod agent_tray;
mod ai;
mod automations;
mod browser;
mod computer;
mod config_file;
mod control;
mod db;
#[allow(clippy::all, clippy::pedantic, dead_code)]
mod dev_bridge;
mod editors;
mod error;
mod fanouts;
mod fs;
mod gateway_process;
mod git;
mod github;
mod hosts;
mod icons;
mod kanban;
mod keybindings;
mod merge_conflicts;
mod onboarding;
mod plugin_distribution;
mod plugins;
mod ports;
pub(crate) use pragma_core::process_env;
mod ci_watches;
mod mini_window;
mod projects;
mod pty;
mod reconnect;
mod scratchpads;
mod script_migration;
mod scripts;
mod secret_file;
mod ssh_host;
mod storage;
mod system1;
mod updates;
mod whiteboards;
mod window_chrome;
#[cfg(target_os = "linux")]
mod window_menu;
mod workspace_mirror;
mod worktrees;
mod wsl;

use pragma_client::router::RouterDb;
use pragma_constants::{
    AgentDecision, AppInfo, DiffSide, KeybindingsConfig, ProjectIcon, ProtocolRpcMethod,
    ShellProfile, Tab, TabKind, CONSTANTS,
};
use pragma_core::tabs::{TabAgentMetadata, TabsRequest};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::menu::PredefinedMenuItem;
use tauri::menu::{Menu, MenuItem, Submenu};
use tauri::{Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

use crate::db::{Db, SplitLayout};
use crate::error::{AppError, AppResult};
use crate::git::GitLocks;
use crate::hosts::{Hosts, LOCAL_HOST};
use crate::pty::PtyClient;

/// Menu item id for "Restart Server" in the Troubleshooting submenu.
const MENU_RESTART_DAEMON: &str = "troubleshooting.restart-daemon";
/// Menu item id for "Reload" in the Troubleshooting submenu: reloads the UI
/// webview only, leaving the server and its sessions running.
const MENU_RELOAD_WEBVIEW: &str = "troubleshooting.reload";
/// Menu item id for "Open Server Logs" in the Troubleshooting submenu.
const MENU_OPEN_DAEMON_LOGS: &str = "troubleshooting.open-daemon-logs";
/// Menu item id for creating a terminal tab from the native menu.
const MENU_NEW_TERMINAL_TAB: &str = "tabs.new-terminal";
/// Menu item id for closing the active tab from the native menu.
const MENU_CLOSE_ACTIVE_TAB: &str = "tabs.close-active";
/// Menu item id for opening the project command palette from the native menu.
const MENU_OPEN_COMMAND_PALETTE: &str = "workspace.open-command-palette";
/// Menu item id for opening the palette directly in command mode.
const MENU_OPEN_COMMAND_MODE: &str = "workspace.open-command-mode";
/// Menu item id for opening a new Pragma Mini window. Handled in Rust; never
/// emitted to a webview.
const MENU_NEW_MINI_WINDOW: &str = "window.new-mini";
/// Accelerator for [`MENU_NEW_MINI_WINDOW`]. Not a user keybinding: it only
/// exists as a native menu chord, like the macOS app-menu items.
const NEW_MINI_WINDOW_ACCELERATOR: &str = "CmdOrCtrl+Shift+N";
/// Menu actions a Pragma Mini window implements itself; every other action is
/// sent to the main window (see [`mini_window::menu_target`]).
const MINI_MENU_ACTIONS: [&str; 2] = [MENU_NEW_TERMINAL_TAB, MENU_CLOSE_ACTIVE_TAB];
/// Menu item id for opening the full-frame Settings view.
const MENU_OPEN_SETTINGS: &str = "settings.open";
/// Menu item id for replaying the guided workspace tour.
const MENU_START_TOUR: &str = "onboarding.start-tour";

/// Accelerators of the workspace menu items. They mirror the default keybindings
/// and are cleared while Settings records a shortcut (see
/// [`set_menu_accelerators_enabled`]), so a chord like Cmd+W is captured instead
/// of closing a tab.
const MENU_ACCELERATORS: [(&str, &str); 5] = [
    (MENU_OPEN_SETTINGS, "CmdOrCtrl+,"),
    (MENU_NEW_TERMINAL_TAB, "CmdOrCtrl+T"),
    (MENU_CLOSE_ACTIVE_TAB, "CmdOrCtrl+W"),
    (MENU_OPEN_COMMAND_PALETTE, "CmdOrCtrl+P"),
    (MENU_OPEN_COMMAND_MODE, "CmdOrCtrl+Shift+P"),
];

/// Returns the accelerator registered for a workspace menu item id, or `None`
/// when the webview owns that chord on this platform.
///
/// Settings is the one exception: outside macOS the menu bar is drawn inside the
/// window, and several Linux desktops hide it entirely, so its chord is handled
/// by the in-app keybinding (`openSettings` in `use-shortcuts.ts`) instead of a
/// menu item the user may never see.
fn menu_accelerator(id: &str) -> Option<&'static str> {
    if id == MENU_OPEN_SETTINGS && !cfg!(target_os = "macos") {
        return None;
    }
    MENU_ACCELERATORS
        .iter()
        .find(|(item_id, _)| *item_id == id)
        .map(|(_, accelerator)| *accelerator)
}

/// Workspace menu accelerators active on this platform, for the dev bridge:
/// jev routes a chord that macOS would hand to the menu bar (and so never to
/// the webview) to the same menu item a real keystroke would fire.
pub(crate) fn dev_menu_accelerators() -> Vec<(&'static str, &'static str)> {
    MENU_ACCELERATORS
        .iter()
        .filter_map(|(id, _)| menu_accelerator(id).map(|accelerator| (*id, accelerator)))
        .chain(std::iter::once((
            MENU_NEW_MINI_WINDOW,
            NEW_MINI_WINDOW_ACCELERATOR,
        )))
        .collect()
}

/// Fires a workspace menu item exactly as choosing it would, for the dev bridge.
pub(crate) fn dev_trigger_menu(app: &tauri::AppHandle, id: &str) -> bool {
    if id == MENU_NEW_MINI_WINDOW {
        mini_window::open_in_background(app);
        return true;
    }
    if id == agent_tray::DEV_CLICK_ID {
        return agent_tray::dev_click(app);
    }
    let known = id == MENU_START_TOUR || MENU_ACCELERATORS.iter().any(|(item, _)| *item == id);
    known && emit_menu_action(app, id)
}

/// Delivers a menu action to the one window that should act on it — the
/// focused mini window for its tab actions, otherwise the main window — rather
/// than broadcasting it, which would open a tab in every window at once.
fn emit_menu_action(app: &tauri::AppHandle, action: &str) -> bool {
    let label = mini_window::menu_target(app, MINI_MENU_ACTIONS.contains(&action));
    app.emit_to(
        tauri::EventTarget::webview_window(label),
        MENU_EVENT,
        action,
    )
    .is_ok()
}

/// The workspace menu items whose accelerators Settings can suspend while
/// recording a keyboard shortcut.
struct WorkspaceAccelerators(Vec<MenuItem<tauri::Wry>>);

/// The Settings menu item's live accelerator, kept in sync with the user's
/// current `openSettings` keybinding by [`sync_settings_menu_accelerator`].
/// `None` until the first `load_keybindings` call resolves, so
/// [`set_menu_accelerators_enabled`] falls back to the built-in default
/// (`CmdOrCtrl+,`) until then.
#[derive(Default)]
struct SettingsMenuAccelerator(std::sync::Mutex<Option<String>>);

/// The Pragma-owned menu items, built once and then placed by the per-platform
/// installer that knows which submenu each platform actually exposes.
struct WorkspaceMenuItems {
    open_settings: MenuItem<tauri::Wry>,
    start_tour: MenuItem<tauri::Wry>,
    new_terminal_tab: MenuItem<tauri::Wry>,
    close_active_tab: MenuItem<tauri::Wry>,
    open_command_palette: MenuItem<tauri::Wry>,
    open_command_mode: MenuItem<tauri::Wry>,
    new_mini_window: MenuItem<tauri::Wry>,
}
/// Tauri event the menu emits to the frontend; payload is one of the menu ids
/// above. The workspace shell handles it so tab lifecycle and feedback stay
/// consistent with their UI controls.
const MENU_EVENT: &str = "pragma:menu";

/// Tauri event emitted for each incoming `pragma://` deep link; payload is the
/// raw URL string. The frontend parses it (`lib/deep-link.ts`) and opens the
/// new-session flow. Deep links that arrive at launch (cold start) instead land in
/// [`PendingDeepLink`] for the frontend to drain once on mount.
const DEEP_LINK_EVENT: &str = "pragma:deep-link";

/// Holds a `pragma://` URL captured during launch, before the frontend has
/// attached its [`DEEP_LINK_EVENT`] listener. The frontend drains it exactly
/// once via [`take_pending_deep_link`]; runtime deep links skip this and are
/// emitted live.
#[derive(Default)]
struct PendingDeepLink(std::sync::Mutex<Option<String>>);

/// Returns and clears any deep link captured at launch. Called by the frontend
/// on mount so a cold-start `pragma://` URL — delivered before the live event
/// listener existed — is not lost.
#[tauri::command]
fn take_pending_deep_link(pending: tauri::State<'_, PendingDeepLink>) -> Option<String> {
    pending.0.lock().ok().and_then(|mut guard| guard.take())
}

use mini_window::MAIN_WINDOW_LABEL;

/// Raises and focuses the main window so a deep link surfaces the app.
///
/// Crucial on macOS: a fullscreen window lives on its own Space, and only the app
/// activating itself (`set_focus` → `makeKeyAndOrderFront:` + `NSApp activate`)
/// makes the OS switch to it. Without this, a `pragma://` link is handled
/// invisibly on the Space the user is currently looking at.
fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        if let Err(error) = window.set_focus() {
            log::warn!("failed to focus main window for deep link: {error}");
        }
    }
}

/// Handles a second launch forwarded by the single-instance guard: the dock /
/// jump-list / desktop action asks for a mini window, anything else raises the
/// main one. A deep link is not handled here — the `deep-link` feature hands
/// the URL to `on_open_url`, which already emits `DEEP_LINK_EVENT`; emitting it
/// here too would open the link twice.
#[cfg(any(target_os = "linux", windows))]
fn on_second_instance(app: &tauri::AppHandle, argv: &[String]) {
    if mini_window::wants_mini(argv) {
        mini_window::open_in_background(app);
    } else {
        focus_main_window(app);
    }
}

/// Wires `pragma://` deep-link delivery: registers the scheme at runtime (needed
/// for Linux/dev where no installed bundle owns it), stashes any launch URL into
/// [`PendingDeepLink`], and forwards every runtime URL to the frontend via
/// [`DEEP_LINK_EVENT`].
fn install_deep_links(app: &tauri::App) {
    app.manage(PendingDeepLink::default());
    // On Linux the scheme is owned by a generated `.desktop` file; register it at
    // runtime so it works without a packaged install (and during development).
    #[cfg(target_os = "linux")]
    if let Err(error) = app.deep_link().register_all() {
        log::warn!("failed to register deep-link schemes: {error}");
    }
    // Capture a URL the app was launched with — the frontend drains it on mount.
    if let Ok(Some(urls)) = app.deep_link().get_current() {
        if let Some(url) = urls.into_iter().next() {
            if let Some(pending) = app.try_state::<PendingDeepLink>() {
                if let Ok(mut guard) = pending.0.lock() {
                    *guard = Some(url.to_string());
                }
            }
            // A cold-start link can land while another app holds a fullscreen
            // Space; surface our window so the new session is actually seen.
            focus_main_window(app.handle());
        }
    }
    let handle = app.handle().clone();
    app.deep_link().on_open_url(move |event| {
        // Bring the app forward first — a fullscreen Pragma on its own macOS
        // Space won't switch into view unless the app activates itself.
        focus_main_window(&handle);
        for url in event.urls() {
            let _ = handle.emit(DEEP_LINK_EVENT, url.to_string());
        }
    });
}

/// Installs the application menu plus Pragma tab and troubleshooting actions.
/// Native accelerators must be menu items: macOS consumes Cmd+W before `WebView`
/// listeners see it, and `WebKit` may consume Cmd+T for a browser tab.
fn install_menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    let menu = Menu::default(app)?;
    install_workspace_menu(app, &menu)?;
    #[cfg(target_os = "linux")]
    window_menu::install(app, &menu)?;
    let restart_daemon = MenuItem::with_id(
        app,
        MENU_RESTART_DAEMON,
        "Restart Server",
        true,
        None::<&str>,
    )?;
    let reload_webview = MenuItem::with_id(app, MENU_RELOAD_WEBVIEW, "Reload", true, None::<&str>)?;
    let open_logs = MenuItem::with_id(
        app,
        MENU_OPEN_DAEMON_LOGS,
        "Open Server Logs",
        true,
        None::<&str>,
    )?;
    let troubleshooting = Submenu::with_items(
        app,
        "Troubleshooting",
        true,
        &[&restart_daemon, &reload_webview, &open_logs],
    )?;
    menu.append(&troubleshooting)?;
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| {
        let action = event.id().as_ref();
        #[cfg(target_os = "linux")]
        if window_menu::handle(app, action, MAIN_WINDOW_LABEL) {
            return;
        }
        if action == MENU_NEW_MINI_WINDOW {
            mini_window::open_in_background(app);
            return;
        }
        if matches!(
            action,
            MENU_RESTART_DAEMON
                | MENU_RELOAD_WEBVIEW
                | MENU_OPEN_DAEMON_LOGS
                | MENU_NEW_TERMINAL_TAB
                | MENU_CLOSE_ACTIVE_TAB
                | MENU_OPEN_COMMAND_PALETTE
                | MENU_OPEN_COMMAND_MODE
                | MENU_OPEN_SETTINGS
                | MENU_START_TOUR
        ) {
            let _ = emit_menu_action(app, action);
        }
    });
    Ok(())
}

/// Installs native workspace actions, including accelerators `WebKit` may consume.
fn install_workspace_menu(app: &tauri::AppHandle, menu: &Menu<tauri::Wry>) -> tauri::Result<()> {
    let open_settings = MenuItem::with_id(
        app,
        MENU_OPEN_SETTINGS,
        "Settings…",
        true,
        menu_accelerator(MENU_OPEN_SETTINGS),
    )?;
    let new_terminal_tab = MenuItem::with_id(
        app,
        MENU_NEW_TERMINAL_TAB,
        "New Terminal Tab",
        true,
        menu_accelerator(MENU_NEW_TERMINAL_TAB),
    )?;
    let close_active_tab = MenuItem::with_id(
        app,
        MENU_CLOSE_ACTIVE_TAB,
        "Close Tab",
        true,
        menu_accelerator(MENU_CLOSE_ACTIVE_TAB),
    )?;
    let open_command_palette = MenuItem::with_id(
        app,
        MENU_OPEN_COMMAND_PALETTE,
        "Open Command Palette",
        true,
        menu_accelerator(MENU_OPEN_COMMAND_PALETTE),
    )?;
    let open_command_mode = MenuItem::with_id(
        app,
        MENU_OPEN_COMMAND_MODE,
        "Open Command Mode",
        true,
        menu_accelerator(MENU_OPEN_COMMAND_MODE),
    )?;
    // No accelerator: replaying the tour is a rare, deliberate action, and an
    // unregistered chord here would shadow one the workspace already owns.
    let start_tour = MenuItem::with_id(app, MENU_START_TOUR, "Guided Tour", true, None::<&str>)?;
    let new_mini_window = MenuItem::with_id(
        app,
        MENU_NEW_MINI_WINDOW,
        CONSTANTS.mini_window.menu_title.as_str(),
        true,
        Some(NEW_MINI_WINDOW_ACCELERATOR),
    )?;
    app.manage(WorkspaceAccelerators(vec![
        open_settings.clone(),
        new_terminal_tab.clone(),
        close_active_tab.clone(),
        open_command_palette.clone(),
        open_command_mode.clone(),
    ]));
    app.manage(SettingsMenuAccelerator::default());

    let items = WorkspaceMenuItems {
        open_settings,
        start_tour,
        new_terminal_tab,
        close_active_tab,
        open_command_palette,
        open_command_mode,
        new_mini_window,
    };
    #[cfg(target_os = "macos")]
    install_macos_workspace_menu(app, menu, &items)?;
    #[cfg(not(target_os = "macos"))]
    install_non_macos_workspace_menu(app, menu, &items)?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn install_macos_workspace_menu(
    app: &tauri::AppHandle,
    menu: &Menu<tauri::Wry>,
    items: &WorkspaceMenuItems,
) -> tauri::Result<()> {
    // Tauri's default app submenu has a generated id, so resolve its stable
    // first position rather than looking up an id that does not exist.
    if let Some(app_menu) = menu
        .items()?
        .into_iter()
        .next()
        .and_then(|item| item.as_submenu().cloned())
    {
        app_menu.insert(&items.open_settings, 2)?;
        app_menu.insert(&items.start_tour, 3)?;
    }
    // Replace File entirely: its default Close Window item keeps Cmd+W even when
    // removed in place on macOS.
    let file_menu = Submenu::with_id_and_items(
        app,
        "file",
        "File",
        true,
        &[
            &items.new_mini_window,
            &PredefinedMenuItem::separator(app)?,
            &items.new_terminal_tab,
            &items.close_active_tab,
            &items.open_command_palette,
            &items.open_command_mode,
        ],
    )?;
    menu.remove_at(1)?;
    menu.insert(&file_menu, 1)?;
    if let Some(window_menu) = menu
        .get("window")
        .and_then(|item| item.as_submenu().cloned())
    {
        // The default macOS Window menu also owns Cmd+W for closing the window.
        window_menu.remove_at(3)?;
    }
    Ok(())
}

/// Installs the workspace actions on Linux and Windows, which share Ctrl-based
/// accelerators. Neither platform gets the macOS app menu, and `Menu::default`
/// gives Linux no File submenu at all, so Pragma's own actions go in a dedicated
/// leading submenu rather than tucked under `Window` — the previous placement
/// left "Settings…" as the last item of an unrelated menu, which on Linux read
/// as "there is no way to open settings".
#[cfg(not(target_os = "macos"))]
fn install_non_macos_workspace_menu(
    app: &tauri::AppHandle,
    menu: &Menu<tauri::Wry>,
    items: &WorkspaceMenuItems,
) -> tauri::Result<()> {
    let separator = PredefinedMenuItem::separator(app)?;
    let pragma_menu = Submenu::with_id_and_items(
        app,
        "pragma",
        "Pragma",
        true,
        &[
            &items.open_settings,
            &items.start_tour,
            &separator,
            &items.new_mini_window,
            &items.new_terminal_tab,
            &items.close_active_tab,
            &items.open_command_palette,
            &items.open_command_mode,
        ],
    )?;
    menu.insert(&pragma_menu, 0)?;
    Ok(())
}

/// Returns the shared application info (name, identifier, version).
#[tauri::command]
fn app_info() -> AppInfo {
    CONSTANTS.app.clone()
}

/// Returns the runtime platform name used to select keybinding chords.
///
/// Pragma targets macOS and Linux only; this collapses to "mac" or "linux".
#[tauri::command]
fn platform_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    }
}

/// Loads the keybindings that actually apply: built-in defaults overlaid with
/// `~/.pragma/keybindings.json` (written on first use) and then, when a project
/// is selected, that project's `.pragma/keybindings.json`.
#[tauri::command(async)]
async fn load_keybindings(
    app_handle: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    project_id: Option<String>,
) -> AppResult<KeybindingsConfig> {
    let global = keybindings::read_or_ensure_text(app_handle.path().home_dir()?)?;
    let Some(project_id) = project_id else {
        let config = keybindings::effective(&global, None)?;
        sync_settings_menu_accelerator(&app_handle, &config);
        return Ok(config);
    };
    // A project without readable bindings (e.g. an unreachable remote host) must
    // still get working shortcuts, so fall back to the global layer alone.
    let project = match config_file::read_scoped(
        app_handle.clone(),
        &db,
        &hosts,
        config_file::ConfigScope::Project,
        Some(project_id),
        CONSTANTS.keybindings.config_file_name.as_str(),
    )
    .await
    {
        Ok(document) => document.contents,
        Err(error) => {
            log::warn!("failed to read project keybindings: {error}");
            String::new()
        }
    };
    let config = keybindings::effective(&global, Some(&project))?;
    sync_settings_menu_accelerator(&app_handle, &config);
    Ok(config)
}

/// Keeps the native macOS "Settings…" menu accelerator in sync with the
/// current `openSettings` keybinding, so remapping it in Settings actually
/// replaces the default Cmd+, instead of leaving both chords live (the
/// webview handles every other platform's chord itself; see
/// `MAC_ONLY_NATIVE_MENU_ACTIONS` in `use-shortcuts.ts`). Runs every time
/// `load_keybindings` resolves — on startup, on project switch, and after
/// Settings saves a binding (which reloads keybindings via
/// `KEYBINDINGS_CHANGED_EVENT`) — so it never drifts from what the webview
/// honors. Best-effort: an unparsable accelerator is logged and left as-is
/// rather than failing keybindings loading entirely.
fn sync_settings_menu_accelerator(app: &tauri::AppHandle, config: &KeybindingsConfig) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let Some(accelerators) = app.try_state::<WorkspaceAccelerators>() else {
        return;
    };
    let Some(item) = accelerators
        .0
        .iter()
        .find(|item| item.id().as_ref() == MENU_OPEN_SETTINGS)
    else {
        return;
    };
    let accelerator = keybindings::mac_accelerator(&config.bindings.open_settings.mac);
    if let Err(error) = item.set_accelerator(Some(accelerator.as_str())) {
        log::warn!("failed to sync Settings menu accelerator to {accelerator:?}: {error}");
        return;
    }
    if let Some(current) = app.try_state::<SettingsMenuAccelerator>() {
        if let Ok(mut guard) = current.0.lock() {
            *guard = Some(accelerator);
        }
    }
}

/// Suspends or restores the native menu accelerators while Settings records a
/// shortcut. Without this, recording Cmd+W would close a tab before the webview
/// ever sees the chord. Settings' own accelerator restores to whatever
/// [`sync_settings_menu_accelerator`] last synced — not the static default —
/// so recording an unrelated shortcut can't momentarily revert a remapped
/// `openSettings` chord back to Cmd+,.
#[tauri::command]
fn set_menu_accelerators_enabled(
    accelerators: tauri::State<'_, WorkspaceAccelerators>,
    settings_accelerator: tauri::State<'_, SettingsMenuAccelerator>,
    enabled: bool,
) -> AppResult<()> {
    for item in &accelerators.0 {
        let id = item.id().as_ref();
        let accelerator: Option<String> = if enabled {
            if id == MENU_OPEN_SETTINGS {
                settings_accelerator
                    .0
                    .lock()
                    .ok()
                    .and_then(|guard| guard.clone())
                    .or_else(|| menu_accelerator(id).map(str::to_string))
            } else {
                menu_accelerator(id).map(str::to_string)
            }
        } else {
            None
        };
        item.set_accelerator(accelerator)?;
    }
    Ok(())
}

/// Reads plugin entries from `~/.pragma/config.json` plus the active project's
/// `.pragma/config.json`, resolving each to a manifest or a per-entry error.
#[tauri::command(async)]
fn read_plugin_manifests(
    app_handle: tauri::AppHandle,
    project_path: Option<String>,
) -> AppResult<Vec<plugins::PluginEntryResult>> {
    let home = app_handle.path().home_dir()?;
    let results = plugins::read_manifests(home, project_path.as_deref().map(std::path::Path::new));
    // Plugin icons load through the asset protocol (`convertFileSrc`), which
    // only serves paths explicitly allowed in its scope. Plugin dirs are
    // arbitrary (global or project-declared), so grant each one
    // here rather than trying to enumerate them statically in tauri.conf.json.
    let scope = app_handle.asset_protocol_scope();
    for result in &results {
        if let Some(manifest) = &result.manifest {
            let _ = scope.allow_directory(&manifest.dir, true);
        }
    }
    Ok(results)
}

/// Reads the JavaScript source of a resolved plugin bundle file.
#[tauri::command(async)]
fn read_plugin_bundle(main_path: String) -> AppResult<String> {
    plugins::read_bundle(std::path::Path::new(&main_path))
}

/// Ensures the local HTTP gateway is running and returns its base URL + token.
#[tauri::command]
async fn gateway_connection_info(
    pty: tauri::State<'_, PtyClient>,
) -> AppResult<pty::GatewayConnectionInfo> {
    let client = pty.inner().clone();
    run_blocking(move || client.gateway_connection_info()).await
}

/// Regenerates the gateway bearer token (kills, deletes the token file, and
/// respawns the gateway) and returns the fresh connection info. Paired devices
/// disconnect until they re-pair with the new token.
#[tauri::command]
async fn regenerate_gateway_token(
    pty: tauri::State<'_, PtyClient>,
) -> AppResult<pty::GatewayConnectionInfo> {
    let client = pty.inner().clone();
    run_blocking(move || client.regenerate_gateway_token()).await
}

/// Lists mobile installations that have authenticated with the local gateway.
#[tauri::command]
async fn gateway_devices(pty: tauri::State<'_, PtyClient>) -> AppResult<Vec<pty::GatewayDevice>> {
    pty.gateway_devices()
}

/// Starts the remote-access tunnel exposing the local gateway, returning the
/// current tunnel status. Poll `tunnel_status` until it becomes `active`.
#[tauri::command]
async fn tunnel_start(pty: tauri::State<'_, PtyClient>) -> AppResult<serde_json::Value> {
    let client = pty.inner().clone();
    run_blocking(move || {
        client.gateway_connection_info()?;
        client.rpc(
            pragma_constants::ProtocolRpcMethod::Tunnel,
            serde_json::json!({ "action": "start" }),
        )
    })
    .await
}

/// Stops the remote-access tunnel (kills the child); paired devices disconnect.
#[tauri::command]
async fn tunnel_stop(pty: tauri::State<'_, PtyClient>) -> AppResult<()> {
    pty.rpc(
        pragma_constants::ProtocolRpcMethod::Tunnel,
        serde_json::json!({ "action": "stop" }),
    )?;
    Ok(())
}

/// Returns the current remote-access tunnel status.
#[tauri::command]
async fn tunnel_status(pty: tauri::State<'_, PtyClient>) -> AppResult<serde_json::Value> {
    pty.rpc(
        pragma_constants::ProtocolRpcMethod::Tunnel,
        serde_json::json!({ "action": "status" }),
    )
}

/// Re-reads `gateway.keepAwake` so the server takes or releases its sleep
/// inhibitor without restarting the tunnel.
#[tauri::command]
async fn tunnel_sync_keep_awake(pty: tauri::State<'_, PtyClient>) -> AppResult<()> {
    pty.rpc(
        pragma_constants::ProtocolRpcMethod::Tunnel,
        serde_json::json!({ "action": "syncKeepAwake" }),
    )?;
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // PTY spawn carries session + geometry + channel.
async fn pty_spawn(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    mini_sessions: tauri::State<'_, mini_window::MiniSessions>,
    session_id: String,
    worktree_id: String,
    cwd: String,
    cols: u16,
    rows: u16,
    shell: Option<ShellProfile>,
    env: Option<Vec<(String, String)>>,
    stream_generation: u64,
    on_event: Channel<InvokeResponseBody>,
) -> AppResult<()> {
    // Resolve which host owns this worktree's project and pin the session to it,
    // so later session-keyed ops (write/resize/kill) reach the same server.
    let host_id = hosts.host_id_for_worktree(&db, &worktree_id)?;
    let is_local_host = host_id == LOCAL_HOST;
    let client = ssh_host::client_for_host(app, &hosts, &host_id).await?;
    hosts.bind_session(session_id.clone(), host_id)?;
    mini_sessions.track(window.label(), &session_id);
    run_pty_task(move || {
        if is_local_host {
            if let Err(error) = client.ensure_gateway() {
                log::warn!("failed to ensure pragma-gateway before PTY spawn: {error}");
            }
        }
        client.spawn(
            session_id,
            worktree_id,
            cwd,
            cols,
            rows,
            pragma_client::SpawnOptions {
                shell,
                env: env.unwrap_or_default(),
            },
            stream_generation,
            on_event,
        )
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Detached spawn carries session routing and geometry.
async fn pty_spawn_detached(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    mini_sessions: tauri::State<'_, mini_window::MiniSessions>,
    session_id: String,
    worktree_id: String,
    cwd: String,
    cols: u16,
    rows: u16,
    shell: Option<ShellProfile>,
    env: Option<Vec<(String, String)>>,
) -> AppResult<()> {
    let host_id = hosts.host_id_for_worktree(&db, &worktree_id)?;
    let is_local_host = host_id == LOCAL_HOST;
    let client = ssh_host::client_for_host(app, &hosts, &host_id).await?;
    hosts.bind_session(session_id.clone(), host_id)?;
    mini_sessions.track(window.label(), &session_id);
    run_pty_task(move || {
        if is_local_host {
            if let Err(error) = client.ensure_gateway() {
                log::warn!("failed to ensure pragma-gateway before detached PTY spawn: {error}");
            }
        }
        client.spawn_detached(
            session_id,
            worktree_id,
            cwd,
            cols,
            rows,
            pragma_client::SpawnOptions {
                shell,
                env: env.unwrap_or_default(),
            },
        )
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // PTY attach carries geometry + exact stream identity.
async fn pty_attach(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    session_id: String,
    cols: u16,
    rows: u16,
    cursor: Option<u64>,
    stream_generation: u64,
    on_event: Channel<InvokeResponseBody>,
) -> AppResult<()> {
    // Resolve (and re-bind) the session's host the same way `pty_spawn` does,
    // rather than `hosts.for_session`'s bare in-memory lookup: that binding is
    // lost on every app restart and silently defaults to `local`, which sends
    // a reconnecting remote session's attach at the wrong daemon. That attach
    // then fails, the frontend falls back to `pty_spawn`, and `pty_spawn`
    // (which does resolve the real remote host) collides with the session
    // still alive there — surfacing as "session already exists".
    let client = ssh_host::client_for_session(app, &db, &hosts, &session_id).await?;
    run_pty_task(move || client.attach(session_id, cols, rows, cursor, stream_generation, on_event))
        .await
}

#[tauri::command]
fn pty_detach(
    hosts: tauri::State<'_, Hosts>,
    session_id: String,
    stream_generation: u64,
) -> AppResult<()> {
    hosts
        .for_session(&session_id)?
        .detach(&session_id, stream_generation);
    Ok(())
}

#[tauri::command]
fn pty_write(hosts: tauri::State<'_, Hosts>, session_id: String, data: String) -> AppResult<()> {
    // This synchronous command only resolves in-memory host state and performs
    // a bounded non-blocking enqueue. Socket I/O stays on pragma-client's writer
    // thread, so command invocation order is preserved without blocking the UI.
    hosts.for_session(&session_id)?.write(session_id, data)
}

#[tauri::command]
async fn pty_resize(
    hosts: tauri::State<'_, Hosts>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> AppResult<()> {
    let client = hosts.for_session(&session_id)?;
    run_pty_task(move || client.resize(session_id, cols, rows)).await
}

#[tauri::command]
async fn pty_kill(hosts: tauri::State<'_, Hosts>, session_id: String) -> AppResult<()> {
    let client = hosts.for_session(&session_id)?;
    let sid = session_id.clone();
    run_pty_task(move || client.kill(sid)).await?;
    hosts.unbind_session(&session_id)
}

/// Asks every connected host to terminate every shell whose initial cwd is
/// `path`. Used as a safety net when a worktree is deleted from disk so the
/// user's running processes don't keep an open handle to a now-removed
/// directory. Broadcast because the deletion isn't tied to one resolved host.
#[tauri::command]
async fn pty_kill_for_path(hosts: tauri::State<'_, Hosts>, path: String) -> AppResult<()> {
    let clients = hosts.all_clients()?;
    run_pty_task(move || {
        for client in clients {
            let _ = client.kill_for_cwd(path.clone());
        }
        Ok(())
    })
    .await
}

/// Marks a tab's resolved (`done`) agent indicators as seen once the user views
/// the tab, so the daemon drops them and a later subscriber reconnect doesn't
/// replay (and re-notify) a completion the user already looked at. Broadcast to
/// every host since the tab's agent could be tracked by any of them.
#[tauri::command]
async fn mark_agents_seen(hosts: tauri::State<'_, Hosts>, tab_id: String) -> AppResult<()> {
    let clients = hosts.all_clients()?;
    run_pty_task(move || {
        for client in clients {
            let _ = client.mark_agents_seen(tab_id.clone());
        }
        Ok(())
    })
    .await
}

/// Publishes a command-approval verdict from the approval toast. The server
/// fans it out to agent subscribers so the waiting harness hook (Claude Code) or
/// plugin watcher (cursor/opencode) runs or rejects the command. Broadcast to
/// every host since the tab's agent could be tracked by any of them; only the
/// reporter waiting on this `request_id` acts.
#[tauri::command]
async fn resolve_agent_approval(
    hosts: tauri::State<'_, Hosts>,
    agent: String,
    worktree_id: String,
    tab_id: String,
    request_id: String,
    approved: bool,
) -> AppResult<()> {
    let clients = hosts.all_clients()?;
    let decision = AgentDecision {
        agent,
        worktree_id,
        tab_id,
        request_id,
        approved,
    };
    run_pty_task(move || {
        for client in &clients {
            let _ = client.report_agent_decision(&decision);
        }
        Ok(())
    })
    .await
}

/// Returns, for each given worktree id, whether it belongs to an SSH-routed
/// remote project. Batched so the frontend can resolve many worktrees in one
/// IPC round trip instead of fanning out a call per worktree. A worktree id
/// that fails to resolve (e.g. already deleted) is reported as not remote.
#[tauri::command]
fn worktrees_are_remote(
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    worktree_ids: Vec<String>,
) -> std::collections::HashMap<String, bool> {
    worktree_ids
        .into_iter()
        .map(|worktree_id| {
            let is_remote = hosts
                .host_id_for_worktree(&db, &worktree_id)
                .is_ok_and(|host_id| host_id != LOCAL_HOST);
            (worktree_id, is_remote)
        })
        .collect()
}

/// Opens a live filesystem-change subscription for a worktree, streaming each
/// change to the webview over `on_event`. The worktree's trusted absolute root
/// is resolved from the DB here — no absolute path crosses IPC — and the watch
/// runs on the worktree's host.
#[tauri::command]
async fn watch_worktree_files(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    worktree_id: String,
    subscription_id: u64,
    on_event: Channel<InvokeResponseBody>,
) -> AppResult<()> {
    let root = db.worktree(&worktree_id)?.path;
    let client = ssh_host::client_for_worktree(app, &db, &hosts, &worktree_id).await?;
    run_pty_task(move || client.watch_files(subscription_id, worktree_id, root, on_event)).await
}

/// Stops one exact filesystem subscription on whichever host owns it.
#[tauri::command]
fn stop_watching_worktree_files(
    hosts: tauri::State<'_, Hosts>,
    subscription_id: u64,
) -> AppResult<()> {
    for client in hosts.all_clients()? {
        client.stop_watching_files(subscription_id);
    }
    Ok(())
}

async fn run_pty_task(task: impl FnOnce() -> AppResult<()> + Send + 'static) -> AppResult<()> {
    run_blocking(task).await
}

/// Runs blocking host work (socket I/O, a gateway start that waits for
/// readiness) on the blocking pool, so a server outage never parks an async
/// runtime worker for seconds.
async fn run_blocking<T: Send + 'static>(
    task: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| AppError::Daemon(format!("pty task failed: {error}")))?
}

/// Restarts the persistent PTY server (Troubleshooting menu). Kills the running
/// server and spawns a fresh build, terminating every running shell session.
#[tauri::command]
async fn restart_daemon(pty: tauri::State<'_, PtyClient>) -> AppResult<()> {
    let client = pty.inner().clone();
    run_pty_task(move || {
        client.restart()?;
        client.ensure_gateway()
    })
    .await
}

/// Returns the current contents of the server log file (empty if not yet
/// created). Backs the Troubleshooting menu's "Open Server Logs" tab.
#[tauri::command(async)]
fn read_daemon_log(pty: tauri::State<'_, PtyClient>) -> AppResult<String> {
    pty.read_log()
}

#[tauri::command]
fn project_icon(db: tauri::State<'_, Db>, project_id: String) -> AppResult<Option<ProjectIcon>> {
    icons::project_icon(&db, project_id)
}

#[tauri::command(async)]
fn list_tabs(
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    project_id: String,
) -> AppResult<Vec<Tab>> {
    let mut tabs = db.list_tabs(&project_id)?;
    let tab_ids = tabs.iter().map(|tab| tab.id.clone()).collect();
    let Ok(pty) = hosts.for_project(&db, &project_id) else {
        return Ok(tabs);
    };
    let request = TabsRequest::ListAgents { tab_ids };
    let Ok(value) = pty.rpc(ProtocolRpcMethod::Tabs, serde_json::to_value(request)?) else {
        return Ok(tabs);
    };
    let metadata: Vec<TabAgentMetadata> = serde_json::from_value(value)?;
    for tab in &mut tabs {
        let Some(agent) = metadata.iter().find(|agent| agent.tab_id == tab.id) else {
            continue;
        };
        tab.agent_id = Some(agent.agent_id.clone());
        if !tab.user_renamed {
            tab.title.clone_from(&agent.title);
        }
    }
    Ok(tabs)
}

// A tab carries enough locating data (kind/title/url/file/diff side) that the
// create command naturally takes more than clippy's default arg ceiling.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
fn create_tab(
    db: tauri::State<'_, Db>,
    publisher: tauri::State<'_, workspace_mirror::WorkspacePublisher>,
    project_id: String,
    worktree_id: String,
    kind: TabKind,
    title: Option<String>,
    url: Option<String>,
    file_path: Option<String>,
    diff_side: Option<DiffSide>,
    diff_commit: Option<String>,
    pr_number: Option<i64>,
    shell: Option<ShellProfile>,
) -> AppResult<Tab> {
    if matches!(kind, TabKind::Scratchpad) {
        return Err(AppError::InvalidInput(
            "scratchpads must be created with pragma-cli scratchpad create".to_string(),
        ));
    }
    let tab = db.create_tab(
        &project_id,
        &worktree_id,
        kind,
        title,
        url,
        file_path,
        diff_side,
        diff_commit,
        pr_number,
        shell,
    )?;
    publisher.trigger();
    Ok(tab)
}

// A plugin webview tab carries plugin locator fields plus an opaque payload string.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
fn create_plugin_webview_tab(
    db: tauri::State<'_, Db>,
    publisher: tauri::State<'_, workspace_mirror::WorkspacePublisher>,
    project_id: String,
    worktree_id: String,
    title: Option<String>,
    plugin_id: String,
    plugin_view_id: String,
    plugin_payload: Option<String>,
    plugin_dedupe_key: Option<String>,
) -> AppResult<Tab> {
    let tab = db.create_plugin_webview_tab(
        &project_id,
        &worktree_id,
        title,
        Some(plugin_id),
        Some(plugin_view_id),
        plugin_payload,
        plugin_dedupe_key,
    )?;
    publisher.trigger();
    Ok(tab)
}

#[tauri::command(async)]
fn close_tab(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    publisher: tauri::State<'_, workspace_mirror::WorkspacePublisher>,
    tab_id: String,
) -> AppResult<()> {
    let tab = db.tab(&tab_id)?;
    close_tab_record(&app, &db, &hosts, &tab)?;
    publisher.trigger();
    Ok(())
}

/// Stops whatever a tab owns (its terminal session or browser webview) and
/// deletes its row. Callers publish the workspace mirror afterwards.
fn close_tab_record(app: &tauri::AppHandle, db: &Db, hosts: &Hosts, tab: &Tab) -> AppResult<()> {
    match tab.kind {
        TabKind::Terminal => {
            if let Ok(client) = hosts.for_worktree(db, &tab.worktree_id) {
                let _ = client.kill(tab.id.clone());
            }
            let _ = hosts.unbind_session(&tab.id);
        }
        TabKind::Browser => browser::browser_close(app.clone(), tab.id.clone())?,
        TabKind::Editor
        | TabKind::Diff
        | TabKind::PrReview
        | TabKind::Log
        | TabKind::PluginWebview
        | TabKind::Scratchpad
        | TabKind::Whiteboard => {}
    }
    db.delete_tab(&tab.id)
}

#[tauri::command]
fn rename_tab(
    db: tauri::State<'_, Db>,
    publisher: tauri::State<'_, workspace_mirror::WorkspacePublisher>,
    tab_id: String,
    title: String,
) -> AppResult<Tab> {
    let tab = db.rename_tab(&tab_id, &title)?;
    publisher.trigger();
    Ok(tab)
}

/// Persists a shell-driven tab title (OSC 0/2) without touching the
/// `user_renamed` flag. The frontend reducer is responsible for refusing
/// to apply the update when the user has explicitly renamed the tab.
#[tauri::command(async)]
fn set_tab_title(
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    publisher: tauri::State<'_, workspace_mirror::WorkspacePublisher>,
    tab_id: String,
    title: String,
) -> AppResult<Tab> {
    let tab = db.set_tab_title(&tab_id, &title)?;
    if let Ok(pty) = hosts.for_project(&db, &tab.project_id) {
        let _ = pty.rpc(
            ProtocolRpcMethod::Tabs,
            serde_json::to_value(TabsRequest::SetTitle { tab_id, title })?,
        );
    }
    publisher.trigger();
    Ok(tab)
}

/// Records which agent was launched into a terminal tab and seeds the tab's
/// title with the agent's display name (user renames win). The tab shows the
/// agent's icon and ignores shell OSC titles from then on.
#[tauri::command(async)]
fn set_tab_agent(
    db: tauri::State<'_, Db>,
    hosts: tauri::State<'_, Hosts>,
    tab_id: String,
    agent_id: String,
    title: String,
) -> AppResult<()> {
    let tab = db.tab(&tab_id)?;
    let pty = hosts.for_project(&db, &tab.project_id)?;
    pty.rpc(
        ProtocolRpcMethod::Tabs,
        serde_json::to_value(TabsRequest::SetAgent {
            tab: Box::new(tab),
            agent_id,
            title,
        })?,
    )?;
    Ok(())
}

/// Persists the current page URL for a browser tab (session restore).
#[tauri::command]
fn set_tab_url(
    db: tauri::State<'_, Db>,
    publisher: tauri::State<'_, workspace_mirror::WorkspacePublisher>,
    tab_id: String,
    url: String,
) -> AppResult<Tab> {
    let tab = db.set_tab_url(&tab_id, &url)?;
    publisher.trigger();
    Ok(tab)
}

/// Lists the persisted split-pane layouts for a project's worktrees.
#[tauri::command]
fn list_splits(db: tauri::State<'_, Db>, project_id: String) -> AppResult<Vec<SplitLayout>> {
    db.list_splits(&project_id)
}

/// Persists a worktree's split-pane layout (opaque, frontend-owned JSON).
#[tauri::command]
fn set_split_layout(
    db: tauri::State<'_, Db>,
    worktree_id: String,
    layout: String,
) -> AppResult<()> {
    db.set_split_layout(&worktree_id, &layout)
}

/// Clears a worktree's split-pane layout when it collapses back to a single pane.
#[tauri::command]
fn clear_split_layout(db: tauri::State<'_, Db>, worktree_id: String) -> AppResult<()> {
    db.clear_split_layout(&worktree_id)
}

/// Settings key holding the persisted active selection (last active project +
/// per-project last active worktree) as opaque, frontend-owned JSON. Rust never
/// parses the value — it stores and returns the string verbatim, mirroring the
/// split-layout persistence.
const ACTIVE_SELECTION_KEY: &str = "activeSelection";

/// Returns the persisted active selection as opaque, frontend-owned JSON, or
/// `None` on first launch. The frontend parses the shape; Rust is uninvolved.
#[tauri::command]
fn get_active_selection(db: tauri::State<'_, Db>) -> AppResult<Option<String>> {
    db.setting(ACTIVE_SELECTION_KEY)
}

/// Persists the active selection as opaque, frontend-owned JSON.
#[tauri::command]
fn set_active_selection(db: tauri::State<'_, Db>, value: String) -> AppResult<()> {
    db.set_setting(ACTIVE_SELECTION_KEY, &value)
}

/// Reads one plugin-owned storage value as opaque JSON, or `None` if unset.
#[tauri::command]
fn plugin_storage_get(
    db: tauri::State<'_, Db>,
    plugin_id: String,
    key: String,
) -> AppResult<Option<String>> {
    db.plugin_storage_get(&plugin_id, &key)
}

/// Writes one plugin-owned storage value as opaque JSON.
#[tauri::command]
fn plugin_storage_set(
    db: tauri::State<'_, Db>,
    plugin_id: String,
    key: String,
    value: String,
) -> AppResult<()> {
    db.plugin_storage_set(&plugin_id, &key, &value)
}

/// Deletes one plugin-owned storage value.
#[tauri::command]
fn plugin_storage_delete(
    db: tauri::State<'_, Db>,
    plugin_id: String,
    key: String,
) -> AppResult<()> {
    db.plugin_storage_delete(&plugin_id, &key)
}

/// Wires the app's managed state, menu, and dev-only plugins during Tauri setup.
/// Extracted from `run` so the builder chain stays readable (and within the
/// per-function line budget).
fn setup_app(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        app.handle().plugin(
            tauri_plugin_log::Builder::default()
                .level(log::LevelFilter::Info)
                .build(),
        )?;
    }
    let app_data_dir = app.path().app_data_dir()?;
    // Resolve this build's isolation channel once: production shares the stable
    // `pragma` channel; every dev build gets a `pragma-dev-<hash>` unique to the
    // worktree it was compiled in. The channel scopes BOTH the per-instance data
    // dir (`SQLite` DB + GitHub token) and the daemon, so a dev build can never read
    // or corrupt the production store — or another worktree's — and never attaches
    // to the wrong daemon.
    let channel = pty::instance_channel(app.config().product_name.as_deref());
    let data_dir = pty::instance_data_dir(&app_data_dir, &channel);
    std::fs::create_dir_all(&data_dir)?;
    // Where the helper ended up, so the server can put it on every session's
    // `PATH` instead of re-deriving the install layout (Windows has no `HOME`).
    let cli_path = match agent_cli::ensure_installed(app.handle(), &data_dir, &channel) {
        Ok(path) => Some(path),
        Err(error) => {
            log::warn!("failed to install pragma-cli: {error}");
            None
        }
    };
    let router = RouterDb::open(data_dir.join("router.db"))?;
    app.manage(Db::open(data_dir.join("pragma.db"))?);
    let tokens = github::TokenStore::new(&data_dir);
    app.manage(tokens.clone());
    app.manage(system1::System1KeyStore::new(&data_dir));
    let resource_dir = app.path().resource_dir().ok();
    let pty = PtyClient::new(app_data_dir, channel, resource_dir, cli_path);
    // The local client stays managed for host-agnostic consumers (agent event
    // bridge, server restart/logs); `Hosts` owns the project → host routing and
    // the per-host clients, and is what the worktree/session commands resolve.
    app.manage(pty.clone());
    app.manage(Hosts::new(pty.clone(), router));
    app.manage(GitLocks::default());
    app.manage(mini_window::MiniSessions::default());
    app.manage(computer::ComputerPreviewStreams::default());
    app.manage(plugin_distribution::PluginInstaller::default());
    app.manage(ai::LoginRegistry::default());
    app.manage(ai::AskRegistry::default());
    app.manage(control::BrowserHistory::default());
    // Mirror the workspace (projects/worktrees/tabs) to pragma-server so a paired
    // phone can render the session launcher without being the controller. Debounced
    // on a worker thread; never reads SQLite on the mac main thread.
    let workspace_publisher = workspace_mirror::WorkspacePublisher::start(app.handle().clone());
    // Seed the server's cached snapshot at launch so a phone pairing with a
    // freshly-started desktop sees its projects/worktrees/tabs immediately,
    // rather than an empty list until the first mutation triggers a publish.
    workspace_publisher.trigger();
    app.manage(workspace_publisher);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        window_chrome::apply(&window);
    }
    updates::load_ui_overlay(app.handle());
    install_menu(app.handle())?;
    agent_tray::install(app.handle());
    install_deep_links(app);
    // A cold start from the Windows jump list or the Linux desktop action.
    if mini_window::wants_mini(std::env::args()) {
        mini_window::open_in_background(app.handle());
    }
    // The GitHub token now belongs to the host, so a phone can open a pull
    // request with no desktop window running. A token this app stored before
    // that move is handed over once, in the background: it needs the server to
    // be up, and nothing on screen depends on the result.
    migrate_github_token_in_background(tokens, pty.clone());
    ensure_gateway_in_background(pty.clone());
    agent_events::start_for(app.handle().clone(), pty.clone());
    fanouts::start_for(app.handle().clone(), pty.clone());
    computer::start(app.handle().clone(), pty.clone());
    automations::start(app.handle().clone(), pty.clone());
    control::start(app.handle().clone(), pty, LOCAL_HOST.to_string());
    ssh_host::reconnect_remote_hosts(app.handle().clone());
    let home_dir = app.path().home_dir()?;
    if let Err(error) = agent_sounds::seed_bundled_sounds(app.handle(), &home_dir) {
        log::warn!("failed to seed bundled agent sounds: {error}");
    }
    if let Err(error) = keybindings::load_or_ensure(home_dir) {
        log::warn!("failed to load keybindings config: {error}");
    }
    if cfg!(debug_assertions) {
        if let Err(error) = dev_bridge::start_bridge(app.handle()).map(|_| ()) {
            log::warn!("failed to start the jev dev bridge: {error}");
        }
    }
    Ok(())
}

fn ensure_gateway_in_background(pty: PtyClient) {
    std::thread::spawn(move || {
        if let Err(error) = pty.ensure_gateway() {
            log::warn!("failed to start pragma-gateway: {error}");
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[allow(clippy::too_many_lines)] // The Tauri builder is one long registration chain.
pub fn run() {
    // First thing in the process: macOS launchd hands a GUI app an
    // `RLIMIT_NOFILE` soft limit of 256, and every child we spawn from here on
    // (the server, the gateway, sidecars, and every shell in a terminal tab)
    // inherits whatever is in force at spawn time. Raising it here is what stops
    // a busy session from exhausting fds. Best-effort: a refused raise still
    // runs, just with the inherited ceiling.
    match pragma_protocol::limits::raise_open_file_limit() {
        Ok(limit) => log::info!("open-file soft limit: {limit}"),
        Err(error) => log::warn!("could not raise the open-file limit: {error}"),
    }
    let context = tauri::generate_context!();
    let builder = tauri::Builder::default();
    // Must be the first plugin: it decides whether this process is the primary
    // instance before anything else initialises. On Linux and Windows a
    // `pragma://` URL otherwise launches a *second* Pragma, which then fights the
    // running one for the server lock and never delivers the link; the
    // `deep-link` feature forwards the URL to the primary instance's
    // `on_open_url` handler instead. macOS routes URLs to the running app itself.
    //
    // The plugin's own uniqueness key must not be the bare `identifier` from
    // tauri.conf.json: that is shared by production and every "Pragma Dev"
    // worktree, so a second dev checkout would redirect into the first
    // instance instead of starting its own isolated one (see the "instance
    // channel" isolation in `pty::instance_channel`/apps/pragma/AGENTS.md).
    // On Linux the D-Bus service id can be scoped per channel directly. On
    // Windows `tauri-plugin-single-instance` hardcodes its named mutex to
    // `Config::identifier` with no override, so there we only install the
    // guard for the production channel and let every dev worktree run
    // unguarded, exactly as it did before this plugin existed.
    #[cfg(target_os = "linux")]
    let builder = {
        let channel = pty::instance_channel(context.config().product_name.as_deref());
        builder.plugin(
            tauri_plugin_single_instance::Builder::new()
                .dbus_id(format!("{}.{channel}", context.config().identifier))
                .callback(|app, argv, _cwd| on_second_instance(app, &argv))
                .build(),
        )
    };
    #[cfg(windows)]
    let builder = {
        let channel = pty::instance_channel(context.config().product_name.as_deref());
        if channel == pragma_protocol::PROD_CHANNEL {
            builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
                on_second_instance(app, &argv);
            }))
        } else {
            builder
        }
    };
    builder
        .register_uri_scheme_protocol("pragma-ui", |context, request| {
            updates::ui_overlay_response(context.app_handle(), request.uri().path())
        })
        .plugin(tauri_plugin_decorum::init())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_shortcuts([computer::emergency_stop_shortcut()])
                .unwrap_or_else(|error| {
                    log::warn!("could not register the computer-use stop shortcut: {error}");
                    tauri_plugin_global_shortcut::Builder::new()
                })
                .with_handler(|app, _shortcut, event| {
                    if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        computer::emergency_stop(app);
                    }
                })
                .build(),
        )
        .setup(setup_app)
        .invoke_handler(tauri::generate_handler![
            app_info,
            platform_name,
            updates::get_update_runtime,
            updates::check_for_update,
            updates::apply_update,
            updates::confirm_ui_overlay,
            updates::take_completed_update,
            load_keybindings,
            set_menu_accelerators_enabled,
            read_plugin_manifests,
            read_plugin_bundle,
            plugin_distribution::install_official_plugin,
            plugin_distribution::available_plugin_binaries,
            onboarding::onboarding_state,
            onboarding::set_onboarding_completed,
            onboarding::set_onboarding_tour_completed,
            onboarding::install_pragma_skill,
            plugin_distribution::agent_plugin_prompt_dismissed,
            plugin_distribution::set_agent_plugin_prompt_dismissed,
            gateway_connection_info,
            regenerate_gateway_token,
            gateway_devices,
            config_file::read_config,
            config_file::write_config,
            config_file::read_theme,
            config_file::write_theme,
            config_file::read_keybindings_file,
            config_file::write_keybindings_file,
            config_file::read_project_scripts_file,
            config_file::write_project_scripts_file,
            agent_sounds::list_agent_sounds,
            agent_sounds::read_agent_sound,
            agent_sounds::import_agent_sound,
            tunnel_start,
            tunnel_stop,
            tunnel_status,
            tunnel_sync_keep_awake,
            pty_spawn,
            pty_spawn_detached,
            pty_attach,
            pty_detach,
            pty_write,
            pty_resize,
            pty_kill,
            pty_kill_for_path,
            watch_worktree_files,
            stop_watching_worktree_files,
            mark_agents_seen,
            resolve_agent_approval,
            worktrees_are_remote,
            take_pending_deep_link,
            restart_daemon,
            read_daemon_log,
            projects::list_projects,
            projects::add_project,
            projects::project_directory_is_git,
            projects::init_project_git,
            projects::remove_project,
            projects::set_project_icon,
            projects::clone_project,
            projects::get_projects_directory,
            ssh_host::connect_remote_project,
            wsl::list_wsl_distros,
            worktrees::list_worktrees,
            worktrees::touch_worktree_mru,
            worktrees::list_worktree_mru,
            worktrees::create_worktree,
            worktrees::worktree_status,
            worktrees::rename_worktree,
            worktrees::hide_worktree,
            worktrees::delete_worktree,
            scripts::load_project_scripts,
            scripts::run_worktree_commands,
            scripts::cancel_worktree_commands,
            scripts::run_project_scripts,
            script_migration::detect_script_migration,
            script_migration::apply_script_migration,
            script_migration::dismiss_script_migration,
            editors::open_worktree,
            agent_notifications::show_agent_notification,
            control::start_agent,
            control::exec_in_worktree,
            scratchpads::scratchpad_prompt_agent,
            scratchpads::export_scratchpad_html,
            scratchpads::list_scratchpads,
            scratchpads::open_scratchpad_tab,
            ci_watches::ci_watch_rpc,
            whiteboards::create_whiteboard,
            whiteboards::get_whiteboard,
            whiteboards::list_whiteboards,
            whiteboards::edit_whiteboard,
            whiteboards::delete_whiteboard,
            whiteboards::view_whiteboard,
            whiteboards::open_whiteboard_tab,
            project_icon,
            list_tabs,
            create_tab,
            create_plugin_webview_tab,
            close_tab,
            rename_tab,
            set_tab_title,
            set_tab_agent,
            agent_sessions::prepare_agent_launch,
            agent_sessions::restore_agent_session,
            agent_sessions::session_restore_status,
            set_tab_url,
            list_splits,
            set_split_layout,
            clear_split_layout,
            get_active_selection,
            set_active_selection,
            plugin_storage_get,
            plugin_storage_set,
            plugin_storage_delete,
            kanban::list_kanban_cards,
            kanban::read_kanban_preferences,
            kanban::write_kanban_preferences,
            kanban::create_kanban_card,
            kanban::update_kanban_card,
            kanban::delete_kanban_card,
            fs::list_dir_entries,
            fs::create_file,
            fs::create_folder,
            fs::path_exists,
            fs::read_file,
            fs::read_file_chunk,
            fs::write_file,
            fs::write_file_bytes,
            fs::save_dropped_file,
            fs::rename_file,
            fs::delete_file,
            fs::palette_search,
            fs::cancel_palette_search,
            storage::scan_worktree_storage,
            storage::cancel_worktree_storage_scan,
            storage::delete_ignored_folder,
            ports::list_open_ports,
            git::worktree_changes,
            git::worktree_commits,
            git::worktrees_merged_status,
            git::file_diff,
            git::commit_file_diff,
            git::discard_unstaged_file,
            git::discard_all_unstaged,
            git::stage_file,
            git::stage_all,
            git::unstage_file,
            git::unstage_all,
            git::commit_staged,
            git::merge_worktree_to_parent,
            github::github_auth_status,
            github::github_token,
            github::github_sign_out,
            github::set_github_setup_dismissed,
            github::github_use_cli_token,
            github::github_start_device_flow,
            github::github_poll_device_flow,
            github::github_repo_ref,
            github::github_default_pr_title,
            github::github_fetch_and_sync,
            github::github_pull_branch,
            github::github_sync_branch,
            github::github_merge_base_branch,
            github::github_abort_merge,
            github::github_merge_in_progress,
            github::github_unmerged_paths,
            github::github_push_branch,
            github::github_pr_file_diff,
            github::github_delete_remote_branch,
            ai::ai_status,
            ai::ai_auth_methods,
            ai::ai_set_api_key,
            ai::ai_logout,
            ai::ai_setup_dismissed,
            ai::set_ai_setup_dismissed,
            ai::ai_generate_commit_message,
            merge_conflicts::ai_resolve_merge_conflicts,
            merge_conflicts::ai_commit_merge_resolution,
            git::worktree_changes_since,
            git::base_file_diff,
            scratchpads::list_scratchpad_files,
            fanouts::fanout_rpc,
            accounts::accounts_rpc,
            accounts::accounts_launch_env,
            fanouts::list_fanouts,
            fanouts::restore_fanout_tab,
            fanouts::pick_fanout_member,
            computer::computer_rpc,
            computer::computer_start_preview,
            computer::computer_stop_preview,
            ai::ai_generate_pull_request_draft,
            ai::ai_commit_all_and_generate_pull_request_draft,
            ai::ai_inline_edit,
            ai::ai_ask,
            ai::ai_ask_cancel,
            ai::ai_login,
            ai::ai_login_respond,
            ai::ai_login_cancel,
            system1::system1_status,
            system1::system1_set_api_key,
            system1::system1_clear_api_key,
            system1::system1_check,
            system1::system1_auto_select,
            system1::system1_agent_progress,
            agent_tray::set_agent_tray,
            agent_tray::agent_tray_snapshot,
            agent_tray::open_agent_tray_target,
            agent_tray::set_agent_tray_height,
            agent_tray::hide_agent_tray,
            system1::read_automode,
            system1::write_automode,
            automations::register_automation_roots,
            automations::list_automations,
            automations::approve_automation,
            automations::reject_automation,
            automations::run_automation_now,
            automations::read_automation_source,
            automations::write_automation_source,
            browser::browser_create,
            browser::browser_frame_height,
            browser::browser_set_bounds,
            browser::browser_set_visible,
            browser::browser_focus,
            browser::browser_navigate,
            browser::browser_back,
            browser::browser_forward,
            browser::browser_reload,
            browser::browser_devtools,
            browser::browser_clear_data,
            browser::browser_open_external,
            browser::browser_close,
            browser::browser_scroll,
            browser::browser_design_set,
            browser::browser_focus_element,
            browser::browser_click,
            browser::browser_eval,
            browser::browser_find_set,
            browser::browser_find_seek,
            browser::browser_find_clear,
            browser::browser_screenshot_tab,
            browser::browser_screenshot,
            browser::browser_snapshot,
            dev_bridge::__dev_bridge_result
        ])
        .build(context)
        .expect("error while running tauri application")
        .run(|app_handle, event| {
            // The dock menu needs the app delegate, which exists only once the
            // event loop is running.
            match event {
                tauri::RunEvent::Ready => mini_window::install_dock_menu(app_handle),
                tauri::RunEvent::WindowEvent {
                    label,
                    event: tauri::WindowEvent::Destroyed,
                    ..
                } => {
                    if mini_window::is_mini_label(&label) {
                        mini_window::end_window_sessions(app_handle, &label);
                    }
                    agent_tray::on_window_destroyed(app_handle, &label);
                }
                tauri::RunEvent::WindowEvent {
                    label,
                    event: tauri::WindowEvent::Focused(false),
                    ..
                } if label == CONSTANTS.agent_tray.window_label.as_str() => {
                    agent_tray::on_focus_lost(app_handle);
                }
                tauri::RunEvent::Exit => mini_window::end_all_sessions(app_handle),
                _ => {}
            }
        });
}

/// Hands a legacy desktop-stored GitHub token to the host, once.
///
/// On a worker thread because it waits for the server: a migration is not worth
/// delaying the window for, and a failure only means the user signs in again.
fn migrate_github_token_in_background(tokens: github::TokenStore, pty: PtyClient) {
    std::thread::spawn(move || {
        if let Err(error) = tokens.migrate_to_host(&pty) {
            log::warn!("failed to migrate GitHub token to the host: {error}");
        }
    });
}
