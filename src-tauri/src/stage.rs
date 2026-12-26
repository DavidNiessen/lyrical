//! The window the audience sees.

use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

use crate::desk::{Desk, tell};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    pub id: String,
    pub width: u32,
    pub height: u32,
    /// Whether the control window is on this display.
    pub in_use: bool,
}

pub fn displays(app: &AppHandle) -> tauri::Result<Vec<Display>> {
    let here = app
        .get_webview_window("main")
        .and_then(|w| w.current_monitor().ok().flatten())
        .map(|m| *m.position());
    let mut displays: Vec<(i32, Display)> = app
        .available_monitors()?
        .into_iter()
        .map(|monitor| {
            let (at, size) = (*monitor.position(), *monitor.size());
            let display = Display {
                id: format!("{},{}", at.x, at.y),
                width: size.width,
                height: size.height,
                in_use: Some(at) == here,
            };
            (at.x, display)
        })
        .collect();
    displays.sort_by_key(|(x, _)| *x);
    Ok(displays.into_iter().map(|(_, display)| display).collect())
}

/// Opens the stage on a display, or moves it there.
pub fn open(app: &AppHandle, display: Option<String>) -> tauri::Result<()> {
    let known = displays(app)?;
    let target = known
        .iter()
        .find(|d| Some(&d.id) == display.as_ref())
        .or_else(|| known.iter().find(|d| !d.in_use))
        .or(known.first());
    let window = match app.get_webview_window("stage") {
        Some(window) => {
            window.set_fullscreen(false)?;
            window
        }
        None => WebviewWindowBuilder::new(app, "stage", WebviewUrl::App("stage.html".into()))
            .title("Lyrical stage")
            .decorations(false)
            .visible(false)
            .inner_size(960.0, 540.0)
            .background_color(tauri::webview::Color(9, 8, 10, 255))
            .build()?,
    };
    if let Some(target) = target {
        let monitor = app
            .available_monitors()?
            .into_iter()
            .find(|m| format!("{},{}", m.position().x, m.position().y) == target.id);
        if let Some(monitor) = monitor {
            let at = monitor.position();
            window.set_position(PhysicalPosition::new(at.x + 40, at.y + 40))?;
        }
        *app.state::<Desk>().stage_display.lock() = Some(target.id.clone());
    }
    window.show()?;
    window.set_fullscreen(true)?;
    tell(app, "stage", target.map(|t| t.id.clone()));
    Ok(())
}

pub fn close(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("stage") {
        window.destroy()?;
    }
    Ok(())
}

pub fn closed(app: &AppHandle) {
    if let Some(desk) = app.try_state::<Desk>() {
        *desk.stage_display.lock() = None;
    }
    tell(app, "stage", None::<String>);
}
