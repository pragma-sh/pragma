//! The agents as a popover window under (or over) the icon, for macOS and
//! Windows.
//!
//! The window runs the ordinary frontend bundle, which renders its tray root
//! when the label is `constants.agentTray.windowLabel`. It is created on the
//! first click and then only hidden, and it appears once the page has reported
//! its content height, so it never flashes empty or at the wrong size.

use std::time::{Duration, Instant};

use pragma_constants::CONSTANTS;
use tauri::tray::{MouseButtonState, TrayIconEvent};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, Rect, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use super::AgentTray;
use crate::{updates, window_chrome};

/// Clicking the icon while the popover is open first takes its focus, which
/// hides it. A click this soon afterwards is that same click: stay closed.
const REOPEN_GUARD: Duration = Duration::from_millis(300);

/// Space between the popover and the icon or screen edge, in logical px.
const GAP: f64 = 6.0;

/// macOS menu extras open on press; Windows tray icons act on release.
const TOGGLE_ON: MouseButtonState = if cfg!(target_os = "macos") {
    MouseButtonState::Down
} else {
    MouseButtonState::Up
};

/// Where the popover belongs and whether it is waiting to be shown.
#[derive(Default)]
pub(super) struct PanelState {
    placement: Option<Placement>,
    height: Option<f64>,
    show_when_sized: bool,
    hidden_at: Option<Instant>,
}

/// A rectangle in logical px.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// The clicked icon and the usable part of the screen it is on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placement {
    icon: Area,
    screen: Area,
}

impl Placement {
    /// The popover's height, kept within its limit and the screen.
    fn fit_height(&self, content: f64) -> f64 {
        content
            .min(as_f64(CONSTANTS.agent_tray.max_height.get()))
            .min(self.screen.height - 2.0 * GAP)
            .max(1.0)
    }

    /// Top-left corner: centred on the icon and below it, or above it when the
    /// icon sits in a bottom taskbar.
    fn origin(&self, width: f64, height: f64) -> (f64, f64) {
        let Area {
            x: left,
            y: top,
            width: screen_width,
            height: screen_height,
        } = self.screen;
        let rightmost = left + screen_width - width - GAP;
        let x = (self.icon.x + (self.icon.width - width) / 2.0)
            .min(rightmost)
            .max(left + GAP);
        let below = self.icon.y + self.icon.height + GAP;
        let y = if below + height <= top + screen_height {
            below
        } else {
            (self.icon.y - height - GAP).max(top + GAP)
        };
        (x, y)
    }
}

/// Toggles the popover when the icon is clicked.
pub(super) fn on_tray_event(app: &AppHandle, event: &TrayIconEvent) {
    if let TrayIconEvent::Click {
        rect, button_state, ..
    } = event
    {
        if *button_state == TOGGLE_ON {
            toggle(app, rect);
        }
    }
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(CONSTANTS.agent_tray.window_label.as_str())
}

pub(super) fn toggle(app: &AppHandle, icon: &Rect) {
    let window = window(app);
    if window
        .as_ref()
        .is_some_and(|window| window.is_visible().unwrap_or(false))
    {
        hide(app);
        return;
    }
    let placement = placement(app, icon);
    {
        let tray = app.state::<AgentTray>();
        let mut state = tray.lock();
        if state
            .panel
            .hidden_at
            .is_some_and(|hidden| hidden.elapsed() < REOPEN_GUARD)
        {
            return;
        }
        state.panel.placement = placement;
        state.panel.show_when_sized = true;
    }
    if window.is_some() {
        // The page already reported its height, unless it is still loading, in
        // which case its first report shows the window.
        present(app);
    } else {
        // Off the event callback: building a webview inside native event
        // dispatch is not safe on every platform (see `mini_window`).
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = open(&app) {
                log::warn!("failed to open the agent tray popover: {error}");
            }
        });
    }
}

/// Resolves the clicked icon's screen, in logical px.
fn placement(app: &AppHandle, icon: &Rect) -> Option<Placement> {
    let corner = icon.position.to_physical::<f64>(1.0);
    let monitor = app
        .monitor_from_point(corner.x, corner.y)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let scale = monitor.scale_factor();
    let position = icon.position.to_logical::<f64>(scale);
    let size = icon.size.to_logical::<f64>(scale);
    let work_position = monitor.work_area().position.to_logical::<f64>(scale);
    let work_size = monitor.work_area().size.to_logical::<f64>(scale);
    Some(Placement {
        icon: Area {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
        },
        screen: Area {
            x: work_position.x,
            y: work_position.y,
            width: work_size.width,
            height: work_size.height,
        },
    })
}

fn open(app: &AppHandle) -> tauri::Result<()> {
    let config = &CONSTANTS.agent_tray;
    let url = updates::active_ui_overlay_url(app).map_or_else(
        || WebviewUrl::App("index.html".into()),
        WebviewUrl::External,
    );
    let builder = WebviewWindowBuilder::new(app, config.window_label.as_str(), url)
        .title(&app.package_info().name)
        .inner_size(as_f64(config.width.get()), as_f64(config.max_height.get()))
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .accept_first_mouse(true)
        .theme(Some(tauri::Theme::Dark))
        .disable_drag_drop_handler();
    // Same rule as the main window: only macOS has a blur to show through.
    #[cfg(target_os = "macos")]
    let builder = builder.transparent(true);
    let window = builder.build()?;
    window_chrome::apply_popover(&window);
    Ok(())
}

/// Records the page's content height, resizing (and first showing) the window.
pub(super) fn set_height(app: &AppHandle, height: f64) {
    if !height.is_finite() {
        return;
    }
    app.state::<AgentTray>().lock().panel.height = Some(height);
    present(app);
}

/// Sizes and places the window, and shows it if it is waiting to be.
fn present(app: &AppHandle) {
    let (placement, height, show) = {
        let tray = app.state::<AgentTray>();
        let mut state = tray.lock();
        let Some(height) = state.panel.height else {
            return;
        };
        let show = std::mem::take(&mut state.panel.show_when_sized);
        (state.panel.placement, height, show)
    };
    let Some(window) = window(app) else {
        return;
    };
    if let Some(placement) = placement {
        let width = as_f64(CONSTANTS.agent_tray.width.get());
        let height = placement.fit_height(height);
        let (x, y) = placement.origin(width, height);
        let _ = window.set_size(LogicalSize::new(width, height));
        let _ = window.set_position(LogicalPosition::new(x, y));
    }
    if show {
        let _ = window.show();
        // Focus is what makes a click elsewhere dismiss it (`on_focus_lost`).
        let _ = window.set_focus();
    }
}

/// Hides the popover once the user clicks somewhere else.
pub fn on_focus_lost(app: &AppHandle) {
    hide(app);
}

pub(super) fn hide(app: &AppHandle) {
    let Some(window) = window(app) else {
        return;
    };
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    {
        let tray = app.state::<AgentTray>();
        let mut state = tray.lock();
        state.panel.show_when_sized = false;
        state.panel.hidden_at = Some(Instant::now());
    }
    let _ = window.hide();
}

/// Closes the window for good; the next click builds a new one.
pub(super) fn destroy(app: &AppHandle) {
    app.state::<AgentTray>().lock().panel = PanelState::default();
    if let Some(window) = window(app) {
        let _ = window.destroy();
    }
}

#[allow(clippy::cast_precision_loss)] // Window sizes are small positive integers.
fn as_f64(value: u64) -> f64 {
    value as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: f64 = 320.0;

    /// Compares logical px, far below anything visible.
    #[track_caller]
    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    fn placement(icon_x: f64, icon_y: f64, screen: Area) -> Placement {
        Placement {
            icon: Area {
                x: icon_x,
                y: icon_y,
                width: 24.0,
                height: 24.0,
            },
            screen,
        }
    }

    fn screen(y: f64, height: f64) -> Area {
        Area {
            x: 0.0,
            y,
            width: 1440.0,
            height,
        }
    }

    #[test]
    fn opens_centred_below_a_menu_bar_icon() {
        let (x, y) = placement(800.0, 0.0, screen(24.0, 876.0)).origin(WIDTH, 200.0);
        assert_close(x, 652.0);
        assert_close(y, 30.0);
    }

    #[test]
    fn opens_above_a_bottom_taskbar_icon() {
        let (_, y) = placement(800.0, 868.0, screen(0.0, 860.0)).origin(WIDTH, 200.0);
        assert_close(y, 662.0);
    }

    #[test]
    fn stays_on_screen_at_either_edge() {
        let right = placement(1410.0, 0.0, screen(24.0, 876.0)).origin(WIDTH, 200.0);
        assert_close(right.0, 1440.0 - WIDTH - GAP);
        let left = placement(0.0, 0.0, screen(24.0, 876.0)).origin(WIDTH, 200.0);
        assert_close(left.0, GAP);
    }

    #[test]
    fn height_is_capped_by_the_limit_and_the_screen() {
        let tall = placement(0.0, 0.0, screen(24.0, 876.0));
        assert_close(
            tall.fit_height(5000.0),
            as_f64(CONSTANTS.agent_tray.max_height.get()),
        );
        let short = placement(0.0, 0.0, screen(24.0, 300.0));
        assert_close(short.fit_height(5000.0), 300.0 - 2.0 * GAP);
        assert_close(tall.fit_height(120.0), 120.0);
    }
}
