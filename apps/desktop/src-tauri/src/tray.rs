//! LinkForge beside the clock.
//!
//! The window is destroyed when the user closes it, so a LinkForge that only
//! waits holds no web page in memory. The icon stays: a click opens the window
//! again, and the other button opens a small card with the state of the phone.
//! Linux desktops only allow a plain menu there, so the same facts and actions
//! are in a menu on Linux.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalRect, Runtime, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, Wry,
};

use crate::bridge;

const MAIN: &str = "main";
const CARD: &str = "card";
const ICON: &str = "linkforge";

/// Width of the card, and the space between it and the edge of the screen.
const CARD_WIDTH: f64 = 344.0;
const CARD_GAP: f64 = 12.0;

/// Time between two looks at the phone for the tooltip and the menu.
const REFRESH: Duration = Duration::from_secs(10);

/// A press on the icon first closes the open card, because the card loses the
/// focus. Within this time the same press must not open it again.
const SAME_PRESS: Duration = Duration::from_millis(400);

/// Time for the focus to move inside the card.
const FOCUS_SETTLES: Duration = Duration::from_millis(100);

/// What the card needs between two events.
#[derive(Default)]
pub struct CardState {
    icon: Mutex<Option<PhysicalRect<f64, f64>>>,
    closed_at: Mutex<Option<Instant>>,
    /// One window opens or closes at a time. A window that closes while another
    /// one is being built leaves the new one unfinished and invisible.
    turn: tokio::sync::Mutex<()>,
}

/// Put the icon beside the clock and keep its facts fresh.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id(ICON)
        .tooltip("LinkForge")
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| on_icon(tray, &event));
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let menu = if cfg!(target_os = "linux") {
        let menu = PhoneMenu::new(app)?;
        builder = builder
            .menu(&menu.menu)
            .on_menu_event(|app, event| on_menu(app, event.id().as_ref()));
        Some(menu)
    } else {
        None
    };
    let tray = builder.build(app)?;

    tauri::async_runtime::spawn(async move {
        loop {
            let snapshot = match bridge::get_snapshot().await {
                Ok(snapshot) => snapshot,
                // `get_snapshot` already starts a missing daemon again.
                Err(_) => Value::Null,
            };
            let facts = Facts::read(&snapshot);
            let _ = tray.set_tooltip(Some(facts.tooltip()));
            if let Some(menu) = &menu {
                menu.show(&facts);
            }
            tokio::time::sleep(REFRESH).await;
        }
    });
    Ok(())
}

/// Show the window, and build it first when it is closed. Not for the main
/// thread after the start: Windows cannot build a window inside an event.
pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let Some(config) = app.config().app.windows.first() else {
        return;
    };
    let built = WebviewWindowBuilder::from_config(app, config).and_then(|window| window.build());
    match built {
        Ok(window) => {
            let _ = window.set_focus();
        }
        Err(error) => eprintln!("cannot open the window: {error}"),
    }
}

/// Like [`show_main`], from inside an event.
pub fn show_main_soon(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<CardState>();
        let _turn = state.turn.lock().await;
        show_main(&app);
    });
}

/// The first time the window closes, point at the icon: nothing else tells the
/// user that LinkForge is still there.
pub fn explain_once(app: &AppHandle) {
    if cfg!(target_os = "linux") {
        return;
    }
    let Ok(folder) = app.path().app_config_dir() else {
        return;
    };
    let mark = folder.join("tray-explained");
    if mark.exists() || std::fs::create_dir_all(&folder).is_err() {
        return;
    }
    if std::fs::write(&mark, b"").is_ok() {
        open_card(app, "#card-first");
    }
}

/// The card closes like a menu when the user clicks somewhere else.
pub fn card_lost_focus(window: &tauri::Window) {
    if window.label() != CARD || !window.is_visible().unwrap_or(false) {
        return;
    }
    let window = window.clone();
    let lost_at = Instant::now();
    tauri::async_runtime::spawn(async move {
        // A click inside the card moves the focus from its frame to its page,
        // which also looks like a loss for a moment.
        tokio::time::sleep(FOCUS_SETTLES).await;
        let state = window.state::<CardState>();
        let _turn = state.turn.lock().await;
        if window.is_focused().unwrap_or(false) {
            return;
        }
        if let Ok(mut closed_at) = state.closed_at.lock() {
            *closed_at = Some(lost_at);
        }
        let _ = window.destroy();
    });
}

/// The card measured its content: give it that height, beside the icon.
#[tauri::command]
pub fn fit_card(
    window: WebviewWindow,
    state: State<'_, CardState>,
    height: f64,
) -> Result<(), String> {
    let text = |error: tauri::Error| error.to_string();
    let icon = state
        .icon
        .lock()
        .ok()
        .and_then(|icon| *icon)
        .or_else(|| icon_rect(window.app_handle()));
    let monitor = match icon {
        Some(icon) => window
            .monitor_from_point(icon.position.x, icon.position.y)
            .map_err(text)?,
        None => None,
    };
    let monitor = match monitor {
        Some(monitor) => monitor,
        None => window
            .primary_monitor()
            .map_err(text)?
            .ok_or("no monitor")?,
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let limit = f64::from(area.size.height) / scale - 2.0 * CARD_GAP;
    let height = height.clamp(80.0, limit.max(80.0));
    let position = beside(
        icon.map(|icon| (icon.position.x, icon.size.width)),
        icon.map(|icon| icon.position.y),
        (
            f64::from(area.position.x),
            f64::from(area.position.y),
            f64::from(area.size.width),
            f64::from(area.size.height),
        ),
        (CARD_WIDTH * scale, height * scale),
        CARD_GAP * scale,
    );
    window
        .set_size(LogicalSize::new(CARD_WIDTH, height))
        .map_err(text)?;
    window
        .set_position(PhysicalPosition::new(position.0, position.1))
        .map_err(text)?;
    if !window.is_visible().map_err(text)? {
        window.show().map_err(text)?;
        window.set_focus().map_err(text)?;
    }
    Ok(())
}

/// Close the card from the card.
#[tauri::command]
pub fn close_card(window: WebviewWindow) {
    let _ = window.destroy();
}

/// Open the LinkForge window from the card. The card closes by itself when the
/// window takes the focus.
#[tauri::command]
pub async fn open_window(app: AppHandle) {
    let state = app.state::<CardState>();
    let _turn = state.turn.lock().await;
    show_main(&app);
    if let Some(card) = app.get_webview_window(CARD) {
        let _ = card.destroy();
    }
}

/// End LinkForge: the icon, the window and the daemon.
#[tauri::command]
pub async fn quit(app: AppHandle) {
    let _ = bridge::request(json!({ "cmd": "quit" })).await;
    app.exit(0);
}

fn on_icon(tray: &TrayIcon<Wry>, event: &TrayIconEvent) {
    let TrayIconEvent::Click {
        rect,
        button,
        button_state: MouseButtonState::Up,
        ..
    } = event
    else {
        return;
    };
    let app = tray.app_handle();
    match button {
        MouseButton::Left => show_main_soon(app),
        MouseButton::Right if !cfg!(target_os = "linux") => {
            let state = app.state::<CardState>();
            let same_press = state
                .closed_at
                .lock()
                .ok()
                .and_then(|closed_at| *closed_at)
                .is_some_and(|at| at.elapsed() < SAME_PRESS);
            if same_press {
                return;
            }
            if let Ok(mut icon) = state.icon.lock() {
                *icon = Some(PhysicalRect {
                    position: rect.position.to_physical(1.0),
                    size: rect.size.to_physical(1.0),
                });
            }
            open_card(app, "#card");
        }
        _ => {}
    }
}

fn icon_rect(app: &AppHandle) -> Option<PhysicalRect<f64, f64>> {
    let rect = app.tray_by_id(ICON)?.rect().ok()??;
    Some(PhysicalRect {
        position: rect.position.to_physical(1.0),
        size: rect.size.to_physical(1.0),
    })
}

/// Build the card out of sight. It calls [`fit_card`] when it has content.
fn open_card(app: &AppHandle, page: &'static str) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<CardState>();
        let _turn = state.turn.lock().await;
        if app.get_webview_window(CARD).is_some() {
            return;
        }
        let url = WebviewUrl::App(format!("index.html{page}").into());
        let built = WebviewWindowBuilder::new(&app, CARD, url)
            .title("LinkForge")
            .inner_size(CARD_WIDTH, 360.0)
            .decorations(false)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .visible(false)
            .build();
        if let Err(error) = built {
            eprintln!("cannot open the card: {error}");
        }
    });
}

/// Where the card goes, in pixels: centred on the icon, above it when the icon
/// is in the lower half of the screen, and always inside `area`
/// (x, y, width, height). Without an icon it sits in the lower right corner.
fn beside(
    icon_x: Option<(f64, f64)>,
    icon_y: Option<f64>,
    area: (f64, f64, f64, f64),
    card: (f64, f64),
    gap: f64,
) -> (f64, f64) {
    let (left, top, width, height) = area;
    let last_x = left + width - card.0 - gap;
    let last_y = top + height - card.1 - gap;
    let x = icon_x.map_or(last_x, |(x, icon_width)| x + (icon_width - card.0) / 2.0);
    let y = match icon_y {
        Some(y) if y < top + height / 2.0 => top + gap,
        _ => last_y,
    };
    (
        x.min(last_x).max(left + gap).round(),
        y.min(last_y).max(top + gap).round(),
    )
}

/// The few facts that fit in a tooltip or a menu.
#[derive(Debug, Default, PartialEq)]
struct Facts {
    language: String,
    phone: Option<String>,
    battery: Option<u64>,
    notifications: usize,
    screen_open: bool,
}

impl Facts {
    fn read(snapshot: &Value) -> Self {
        Self {
            language: snapshot["settings"]["language"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            phone: snapshot["session"]["peerName"].as_str().map(str::to_owned),
            battery: snapshot["status"]["batteryPercent"].as_u64(),
            notifications: snapshot["notifications"].as_array().map_or(0, Vec::len),
            screen_open: snapshot["mirror"].is_object(),
        }
    }

    /// Only names and numbers, so it needs no translation.
    fn tooltip(&self) -> String {
        match (&self.phone, self.battery) {
            (Some(phone), Some(battery)) => format!("LinkForge\n{phone}, {battery}%"),
            (Some(phone), None) => format!("LinkForge\n{phone}"),
            (None, _) => "LinkForge".to_owned(),
        }
    }
}

/// The menu of Linux desktops.
struct PhoneMenu {
    menu: Menu<Wry>,
    phone: MenuItem<Wry>,
    notifications: MenuItem<Wry>,
    screen: MenuItem<Wry>,
    open: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

impl PhoneMenu {
    fn new(app: &AppHandle) -> tauri::Result<Self> {
        let item =
            |id: &str, enabled| MenuItem::with_id(app, id, "LinkForge", enabled, None::<&str>);
        let phone = item("phone", false)?;
        let notifications = item("notifications", false)?;
        let screen = item("screen", false)?;
        let open = item("open", true)?;
        let quit = item("quit", true)?;
        let menu = Menu::with_items(
            app,
            &[
                &phone,
                &notifications,
                &PredefinedMenuItem::separator(app)?,
                &screen,
                &open,
                &PredefinedMenuItem::separator(app)?,
                &quit,
            ],
        )?;
        let menu = Self {
            menu,
            phone,
            notifications,
            screen,
            open,
            quit,
        };
        menu.show(&Facts::default());
        Ok(menu)
    }

    fn show(&self, facts: &Facts) {
        let words = Words::of(&facts.language);
        let phone = match (&facts.phone, facts.battery) {
            (Some(phone), Some(battery)) => format!("{phone}, {battery}%"),
            (Some(phone), None) => phone.clone(),
            (None, _) => words.waiting.to_owned(),
        };
        let _ = self.phone.set_text(phone);
        let _ = self
            .notifications
            .set_text(format!("{}: {}", words.notifications, facts.notifications));
        let _ = self.screen.set_text(if facts.screen_open {
            words.close_screen
        } else {
            words.open_screen
        });
        let _ = self.screen.set_enabled(facts.phone.is_some());
        let _ = self.open.set_text(words.open);
        let _ = self.quit.set_text(words.quit);
    }
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "open" => show_main_soon(app),
        "screen" => {
            tauri::async_runtime::spawn(async {
                let open = bridge::get_snapshot()
                    .await
                    .is_ok_and(|snapshot| snapshot["mirror"].is_object());
                let done = if open {
                    bridge::stop_mirror().await
                } else {
                    bridge::start_mirror().await
                };
                if let Err(error) = done {
                    eprintln!("phone screen: {error}");
                }
            });
        }
        "quit" => {
            tauri::async_runtime::spawn(quit(app.clone()));
        }
        _ => {}
    }
}

/// Texts of the Linux menu. The card has its own in the window's languages.
struct Words {
    waiting: &'static str,
    notifications: &'static str,
    open_screen: &'static str,
    close_screen: &'static str,
    open: &'static str,
    quit: &'static str,
}

impl Words {
    /// `code` is the choice in Settings; empty follows the system.
    fn of(code: &str) -> &'static Self {
        let system = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        let code = if code.is_empty() { &system } else { code };
        match code.get(..2) {
            Some("it") => &Self {
                waiting: "In attesa del telefono",
                notifications: "Notifiche",
                open_screen: "Apri lo schermo del telefono",
                close_screen: "Chiudi lo schermo del telefono",
                open: "Apri LinkForge",
                quit: "Esci",
            },
            Some("de") => &Self {
                waiting: "Warten auf das Telefon",
                notifications: "Benachrichtigungen",
                open_screen: "Telefonbildschirm öffnen",
                close_screen: "Telefonbildschirm schließen",
                open: "LinkForge öffnen",
                quit: "Beenden",
            },
            Some("es") => &Self {
                waiting: "Esperando al teléfono",
                notifications: "Notificaciones",
                open_screen: "Abrir la pantalla del teléfono",
                close_screen: "Cerrar la pantalla del teléfono",
                open: "Abrir LinkForge",
                quit: "Salir",
            },
            Some("fr") => &Self {
                waiting: "En attente du téléphone",
                notifications: "Notifications",
                open_screen: "Ouvrir l’écran du téléphone",
                close_screen: "Fermer l’écran du téléphone",
                open: "Ouvrir LinkForge",
                quit: "Quitter",
            },
            _ => &Self {
                waiting: "Waiting for the phone",
                notifications: "Notifications",
                open_screen: "Open the phone screen",
                close_screen: "Close the phone screen",
                open: "Open LinkForge",
                quit: "Quit",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (f64, f64, f64, f64) = (0.0, 0.0, 1920.0, 1032.0);

    #[test]
    fn the_card_stays_inside_the_screen() {
        // Beside the clock, centred on the icon would leave the screen.
        assert_eq!(
            beside(
                Some((1880.0, 24.0)),
                Some(1040.0),
                AREA,
                (344.0, 400.0),
                12.0
            ),
            (1564.0, 620.0)
        );
        // A taskbar at the top.
        assert_eq!(
            beside(
                Some((1000.0, 24.0)),
                Some(8.0),
                (0.0, 48.0, 1920.0, 1032.0),
                (344.0, 400.0),
                12.0
            ),
            (840.0, 60.0)
        );
        // No icon: the lower right corner.
        assert_eq!(
            beside(None, None, AREA, (344.0, 400.0), 12.0),
            (1564.0, 620.0)
        );
    }

    #[test]
    fn the_tooltip_names_the_phone_and_its_battery() {
        let facts = Facts::read(&json!({
            "session": { "peerName": "Pixel" },
            "status": { "batteryPercent": 81 },
            "notifications": [{}, {}],
            "mirror": null,
            "settings": { "language": "it" },
        }));
        assert_eq!(facts.tooltip(), "LinkForge\nPixel, 81%");
        assert_eq!(facts.notifications, 2);
        assert!(!facts.screen_open);
        assert_eq!(Facts::read(&Value::Null).tooltip(), "LinkForge");
    }
}
