//! Background mode (ADR-0017 §1, on by default): Regards starts at login and
//! keeps running when its window closes, so snoozed mail comes back and
//! scheduled messages go while the computer is on (ADR-0011).
//!
//! - **Tray:** an icon shows Regards is running. Its menu opens the window,
//!   turns background mode on or off, and quits. Quitting stops the service
//!   too, and with it scheduled work.
//! - **Closing the window** hides it while background mode is on; otherwise it
//!   quits, as before. The first time, a notification says Regards is still
//!   running and where to quit it (the onboarding ADR-0017 asks for).
//! - **At login** the app starts with [`BACKGROUND_ARG`] and no window.
//!   Development builds never register themselves to start at login.
//! - **The window's memory** (Windows): its WebView holds about 100 MB the
//!   service does not need. A window hidden in the tray for [`PARK_AFTER`] is
//!   let go, and one is not made at login at all; [`show`] makes it again,
//!   on the inbox. Not while a message is being written in it
//!   ([`window_keep`]). On macOS and Linux the window stays: the Dock's and
//!   the launcher's count are set through it.
//! - **The settings** live in `desktop.json` in the data directory: background
//!   mode, and whether to show notifications ([`crate::notify`]), both on by
//!   default; and whether to check for updates ([`crate::updates`]), not
//!   asked yet by default.

use crate::badge::BadgeChoices;
use crate::notify::NotifyChoices;
use regards_core::paths::DataDirs;
use regards_ipc::protocol::{DaemonWaitingResult, methods};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, State, WebviewWindowBuilder, Wry};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_window_state::{StateFlags, WindowExt};

/// Given when the app starts at login: start in the tray, with no window.
pub(crate) const BACKGROUND_ARG: &str = "--background";

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    /// Closing the window leaves Regards in the tray.
    background: bool,
    /// Start at login; `None`: as `background` (one setting before).
    start_at_login: Option<bool>,
    notifications: bool,
    /// Told once that closing the window leaves Regards running.
    told_tray: bool,
    /// Check for updates once a day; `None` until the person was asked.
    update_checks: Option<bool>,
    /// The latest version the person was told of.
    told_update: Option<String>,
    /// Which notifications to show.
    notify: NotifyChoices,
    /// The service logs in detail (Settings › Support).
    detailed_logs: bool,
    /// The unread count on the taskbar or dock.
    badge: BadgeChoices,
    /// The window's language (`en`, `fr`, `zh`), for what the shell writes itself.
    language: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            background: true,
            start_at_login: None,
            notifications: true,
            told_tray: false,
            update_checks: None,
            told_update: None,
            notify: NotifyChoices::default(),
            detailed_logs: false,
            badge: BadgeChoices::default(),
            language: None,
        }
    }
}

pub(crate) struct Background {
    file: Option<PathBuf>,
    on: AtomicBool,
    login: AtomicBool,
    notifications: AtomicBool,
    told_tray: AtomicBool,
    update_checks: Mutex<Option<bool>>,
    told_update: Mutex<Option<String>>,
    notify: Mutex<NotifyChoices>,
    detailed_logs: AtomicBool,
    badge: Mutex<BadgeChoices>,
    /// The tray menu's check marks, kept in step with the settings.
    check: Mutex<Option<CheckMenuItem<Wry>>>,
    notify_check: Mutex<Option<CheckMenuItem<Wry>>>,
    /// Its other items, named again when the language changes.
    open_item: Mutex<Option<MenuItem<Wry>>>,
    quit_item: Mutex<Option<MenuItem<Wry>>>,
    language: Mutex<Option<String>>,
}

impl Background {
    /// The saved setting; on when there is none yet.
    pub(crate) fn load(dirs: Option<&DataDirs>) -> Self {
        let file = dirs.map(DataDirs::desktop_settings);
        let settings: Settings = file
            .as_deref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        crate::lang::set(settings.language.as_deref().unwrap_or("en"));
        Self {
            file,
            on: AtomicBool::new(settings.background),
            login: AtomicBool::new(settings.start_at_login.unwrap_or(settings.background)),
            notifications: AtomicBool::new(settings.notifications),
            told_tray: AtomicBool::new(settings.told_tray),
            update_checks: Mutex::new(settings.update_checks),
            told_update: Mutex::new(settings.told_update),
            notify: Mutex::new(settings.notify),
            detailed_logs: AtomicBool::new(settings.detailed_logs),
            badge: Mutex::new(settings.badge),
            check: Mutex::new(None),
            notify_check: Mutex::new(None),
            open_item: Mutex::new(None),
            quit_item: Mutex::new(None),
            language: Mutex::new(settings.language),
        }
    }

    /// The window's language: what the shell writes itself follows it, the
    /// tray at once; kept for the next start.
    pub(crate) fn set_language(&self, language: &str) -> Result<(), String> {
        let language = match language {
            "fr" | "zh" => language,
            _ => "en",
        };
        {
            let mut kept = self.language.lock().expect("never poisoned");
            if kept.as_deref() == Some(language) {
                return Ok(());
            }
            *kept = Some(language.to_owned());
        }
        crate::lang::set(language);
        let tr = crate::lang::tr;
        if let Some(item) = self.open_item.lock().expect("never poisoned").as_ref() {
            let _ = item.set_text(tr("Open Regards"));
        }
        if let Some(item) = self.quit_item.lock().expect("never poisoned").as_ref() {
            let _ = item.set_text(tr("Quit Regards"));
        }
        if let Some(item) = self.check.lock().expect("never poisoned").as_ref() {
            let _ = item.set_text(tr("Run in the background"));
        }
        if let Some(item) = self.notify_check.lock().expect("never poisoned").as_ref() {
            let _ = item.set_text(tr("Show notifications"));
        }
        self.save(self.current())
    }

    /// Closing the window leaves Regards in the tray.
    pub(crate) fn on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    pub(crate) fn login(&self) -> bool {
        self.login.load(Ordering::SeqCst)
    }

    pub(crate) fn notifications(&self) -> bool {
        self.notifications.load(Ordering::SeqCst)
    }

    /// Turn background mode on or off, both its halves: saved, start at
    /// login, and the tray.
    pub(crate) fn set(&self, app: &AppHandle, on: bool) -> Result<(), String> {
        self.set_close_to_tray(on)?;
        self.set_start_at_login(app, on)
    }

    /// Whether closing the window leaves Regards in the tray: saved, and the tray.
    pub(crate) fn set_close_to_tray(&self, on: bool) -> Result<(), String> {
        self.save(Settings {
            background: on,
            ..self.current()
        })?;
        self.on.store(on, Ordering::SeqCst);
        if let Some(check) = self.check.lock().expect("never poisoned").as_ref() {
            let _ = check.set_checked(on);
        }
        Ok(())
    }

    /// Whether Regards starts at login: saved, and the login item.
    pub(crate) fn set_start_at_login(&self, app: &AppHandle, on: bool) -> Result<(), String> {
        self.save(Settings {
            start_at_login: Some(on),
            ..self.current()
        })?;
        self.login.store(on, Ordering::SeqCst);
        start_at_login(app, on);
        Ok(())
    }

    /// Show notifications, or not: saved, and the tray.
    pub(crate) fn set_notifications(&self, on: bool) -> Result<(), String> {
        self.save(Settings {
            notifications: on,
            ..self.current()
        })?;
        self.notifications.store(on, Ordering::SeqCst);
        if let Some(check) = self.notify_check.lock().expect("never poisoned").as_ref() {
            let _ = check.set_checked(on);
        }
        Ok(())
    }

    pub(crate) fn update_checks(&self) -> Option<bool> {
        *self.update_checks.lock().expect("never poisoned")
    }

    /// Check for updates once a day, or not: saved.
    pub(crate) fn set_update_checks(&self, on: bool) -> Result<(), String> {
        self.save(Settings {
            update_checks: Some(on),
            ..self.current()
        })?;
        *self.update_checks.lock().expect("never poisoned") = Some(on);
        Ok(())
    }

    pub(crate) fn badge_choices(&self) -> BadgeChoices {
        self.badge.lock().expect("never poisoned").clone()
    }

    /// What the taskbar or dock counts: saved.
    pub(crate) fn set_badge_choices(&self, choices: BadgeChoices) -> Result<(), String> {
        self.save(Settings {
            badge: choices.clone(),
            ..self.current()
        })?;
        *self.badge.lock().expect("never poisoned") = choices;
        Ok(())
    }

    pub(crate) fn detailed_logs(&self) -> bool {
        self.detailed_logs.load(Ordering::SeqCst)
    }

    /// Log in detail from the service's next start: saved.
    pub(crate) fn set_detailed_logs(&self, on: bool) -> Result<(), String> {
        self.save(Settings {
            detailed_logs: on,
            ..self.current()
        })?;
        self.detailed_logs.store(on, Ordering::SeqCst);
        Ok(())
    }

    pub(crate) fn notify_choices(&self) -> NotifyChoices {
        self.notify.lock().expect("never poisoned").clone()
    }

    /// Which notifications to show: saved.
    pub(crate) fn set_notify_choices(&self, choices: NotifyChoices) -> Result<(), String> {
        self.save(Settings {
            notify: choices.clone(),
            ..self.current()
        })?;
        *self.notify.lock().expect("never poisoned") = choices;
        Ok(())
    }

    pub(crate) fn told_update(&self) -> Option<String> {
        self.told_update.lock().expect("never poisoned").clone()
    }

    /// The person was told of `version`: not again.
    pub(crate) fn set_told_update(&self, version: &str) {
        *self.told_update.lock().expect("never poisoned") = Some(version.to_owned());
        if let Err(error) = self.save(self.current()) {
            crate::applog::app_log!("updates: {error}");
        }
    }

    /// The window was closed into the tray. The first time, say that Regards
    /// keeps running, why, and where to quit it.
    pub(crate) fn hidden(&self, app: &AppHandle) {
        if self.told_tray.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Err(error) = self.save(self.current()) {
            crate::applog::app_log!("background mode: {error}");
        }
        let body = if cfg!(target_os = "macos") {
            "It stays in the menu bar so snoozed mail comes back and scheduled messages go. Quit it from the menu bar icon."
        } else {
            "It stays in the tray so snoozed mail comes back and scheduled messages go. Quit it from the tray icon."
        };
        let shown = app
            .notification()
            .builder()
            .title(crate::lang::tr("Regards is still running"))
            .body(crate::lang::tr(body))
            .show();
        if let Err(error) = shown {
            crate::applog::app_log!("notification: {error}");
        }
    }

    fn current(&self) -> Settings {
        Settings {
            background: self.on(),
            start_at_login: Some(self.login()),
            notifications: self.notifications(),
            told_tray: self.told_tray.load(Ordering::SeqCst),
            update_checks: self.update_checks(),
            told_update: self.told_update(),
            notify: self.notify_choices(),
            detailed_logs: self.detailed_logs(),
            badge: self.badge_choices(),
            language: self.language.lock().expect("never poisoned").clone(),
        }
    }

    fn save(&self, settings: Settings) -> Result<(), String> {
        let file = self.file.as_deref().ok_or("the data directory could not be located")?;
        let json = serde_json::to_vec_pretty(&settings).expect("plain data always serializes");
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(file, json).map_err(|error| format!("cannot save the setting: {error}"))
    }
}

/// The window's language, for what the shell writes itself: the tray,
/// notifications and dialogs.
#[tauri::command]
pub(crate) fn set_language(background: State<'_, Background>, language: String) -> Result<(), String> {
    background.set_language(&language)
}

/// The tray icon and its menu; start at login in line with the setting; the
/// window shown unless Regards started at login.
pub(crate) fn setup(app: &App) -> tauri::Result<()> {
    let background = app.state::<Background>();
    let on = background.on();
    let tr = crate::lang::tr;
    let open = MenuItem::with_id(app, "open", tr("Open Regards"), true, None::<&str>)?;
    let check = CheckMenuItem::with_id(app, "background", tr("Run in the background"), true, on, None::<&str>)?;
    let notify = CheckMenuItem::with_id(
        app,
        "notifications",
        tr("Show notifications"),
        true,
        background.notifications(),
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", tr("Quit Regards"), true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&open, &check, &notify, &PredefinedMenuItem::separator(app)?, &quit],
    )?;
    *background.check.lock().expect("never poisoned") = Some(check.clone());
    *background.notify_check.lock().expect("never poisoned") = Some(notify.clone());
    *background.open_item.lock().expect("never poisoned") = Some(open.clone());
    *background.quit_item.lock().expect("never poisoned") = Some(quit.clone());

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip(crate::dev::named("Regards"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "open" => {
                show(app);
            }
            "background" => {
                // The menu has already toggled its check mark.
                let on = check.is_checked().unwrap_or(true);
                if let Err(error) = app.state::<Background>().set(app, on) {
                    crate::applog::app_log!("background mode: {error}");
                }
            }
            "notifications" => {
                let on = notify.is_checked().unwrap_or(true);
                if let Err(error) = app.state::<Background>().set_notifications(on) {
                    crate::applog::app_log!("notifications: {error}");
                }
            }
            "quit" => self::quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show(tray.app_handle());
            }
        });
    // The mark on Windows and Linux; on macOS, one colour the menu bar tints.
    #[cfg(target_os = "macos")]
    {
        tray = tray
            .icon(tauri::include_image!("icons/tray-template.png"))
            .icon_as_template(true);
    }
    #[cfg(not(target_os = "macos"))]
    {
        tray = tray.icon(tauri::include_image!("icons/tray.png"));
    }
    tray.build(app)?;

    start_at_login(app.handle(), background.login());
    let at_login = std::env::args().any(|arg| arg == BACKGROUND_ARG);
    if !(at_login && on) {
        show(app.handle());
    } else if LET_GO {
        // Made when it is first opened.
        PARKED.store(true, Ordering::SeqCst);
    } else {
        make_main(app.handle(), false);
    }
    Ok(())
}

/// Whether the main window is let go while it waits in the tray, to give
/// its WebView's memory back (see the module docs).
const LET_GO: bool = cfg!(windows);

/// How long the main window waits hidden in the tray before it is let go:
/// opened again sooner, it comes back at once, as it was left.
const PARK_AFTER: Duration = Duration::from_secs(5 * 60);

/// The main window is not there on purpose: let go in the tray, or not made
/// at login. Regards then stays when its last window closes (`main.rs`).
static PARKED: AtomicBool = AtomicBool::new(false);

/// Set while the main window is being made, so a second click does not
/// make another.
static MAKING: AtomicBool = AtomicBool::new(false);

/// The main window being made is to be shown once it is there.
static SHOW_MADE: AtomicBool = AtomicBool::new(false);

/// Counts the times the main window was closed into the tray: a wait to let
/// it go stands only if no later close started another.
static HIDES: AtomicU64 = AtomicU64::new(0);

/// The main window's page has a message being written: keep the window.
static KEEP: AtomicBool = AtomicBool::new(false);

/// Whether the main window is not there on purpose ([`PARKED`]).
pub(crate) fn parked() -> bool {
    PARKED.load(Ordering::SeqCst)
}

/// The main window was closed into the tray: let it go once it has waited
/// there for [`PARK_AFTER`], unless it was opened again or is kept.
pub(crate) fn park_later(app: &AppHandle) {
    if !LET_GO {
        return;
    }
    let hide = HIDES.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(park_after()).await;
        if HIDES.load(Ordering::SeqCst) != hide || KEEP.load(Ordering::SeqCst) {
            return;
        }
        let Some(window) = app.get_webview_window("main") else {
            return;
        };
        if window.is_visible().unwrap_or(true) {
            return;
        }
        // Before it goes: Regards must not quit with its last window.
        PARKED.store(true, Ordering::SeqCst);
        if let Err(error) = window.destroy() {
            PARKED.store(false, Ordering::SeqCst);
            crate::applog::app_log!("window: {error}");
        }
    });
}

/// [`PARK_AFTER`]; in a development build, `REGARDS_PARK_AFTER_SECS` if set,
/// to try it without waiting.
fn park_after() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(secs) = std::env::var("REGARDS_PARK_AFTER_SECS")
        .ok()
        .and_then(|secs| secs.parse().ok())
    {
        return Duration::from_secs(secs);
    }
    PARK_AFTER
}

/// While a message is being written in the main window, it is kept when it
/// waits in the tray: the message is still open when it comes back. Other
/// windows' word is not taken: they are never let go.
#[tauri::command]
pub(crate) fn window_keep(window: tauri::Window, keep: bool) {
    if window.label() == "main" {
        KEEP.store(keep, Ordering::SeqCst);
    }
}

/// Make the main window from its configuration (`create: false` there),
/// shown or not. Async: on Windows a window made on the event loop's own
/// thread can hang.
fn make_main(app: &AppHandle, shown: bool) {
    if shown {
        SHOW_MADE.store(true, Ordering::SeqCst);
    }
    if MAKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let made = match app.config().app.windows.iter().find(|config| config.label == "main") {
            Some(config) => WebviewWindowBuilder::from_config(&app, config)
                .and_then(|builder| builder.build())
                .map_err(|error| error.to_string()),
            None => Err("no main window in the configuration".to_owned()),
        };
        MAKING.store(false, Ordering::SeqCst);
        if let Err(error) = made {
            // The tray can try again.
            SHOW_MADE.store(false, Ordering::SeqCst);
            crate::applog::app_log!("window: {error}");
            return;
        }
        // A new page: nothing is being written in it yet.
        KEEP.store(false, Ordering::SeqCst);
        PARKED.store(false, Ordering::SeqCst);
        if SHOW_MADE.swap(false, Ordering::SeqCst) {
            // Put back as it was left, and shown, on the event loop's thread
            // once the window is all there. From here, the window-state
            // plugin's restore would hold its lock while waiting for that
            // thread, which needs the lock to finish the window: both stop.
            PLACED.store(false, Ordering::Relaxed);
            let shown = app.clone();
            if let Err(error) = app.run_on_main_thread(move || {
                show(&shown);
            }) {
                crate::applog::app_log!("window: {error}");
            }
        }
        // The taskbar's count is drawn on the window: on this one now.
        app.state::<crate::badge::Badge>().poke();
    });
}

/// What of the main window comes back as it was left: its size, its place
/// and whether it was maximised; not whether it was shown (at login it isn't).
pub(crate) const WINDOW_STATE: StateFlags = StateFlags::SIZE
    .union(StateFlags::POSITION)
    .union(StateFlags::MAXIMIZED);

/// The window is put back as it was left when it is first shown, not when it
/// is made: a maximised one would otherwise appear when Regards starts at login.
static PLACED: AtomicBool = AtomicBool::new(false);

/// Bring the window back (from the tray, or a second launch), made again
/// if it is not there (at start, or let go in the tray). Whether it is being
/// made: its page is not there yet to be told anything, and must ask
/// ([`crate::links::open`]).
pub(crate) fn show(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window("main") else {
        make_main(app, true);
        return true;
    };
    if !PLACED.swap(true, Ordering::Relaxed) {
        let _ = window.restore_state(WINDOW_STATE);
    }
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    false
}

/// Set while "Quit Regards?" is asked, so quitting again does not ask twice.
static ASKING: AtomicBool = AtomicBool::new(false);

/// Quit Regards fully (the tray, ⌄ Quit): its daemon stops with it, and with
/// it scheduled work. When some waits for it, ask first.
pub(crate) fn quit(app: &AppHandle) {
    ask_then(app, |app| app.exit(0));
}

/// Close the main window outside background mode, asking first as [`quit`]
/// does: Regards quits once its last window has closed.
pub(crate) fn close_main(app: &AppHandle) {
    ask_then(app, |app| {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.destroy();
        }
    });
}

fn ask_then(app: &AppHandle, then: impl FnOnce(&AppHandle) + Send + 'static) {
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(text) = waiting_text(waiting(&app).await) else {
            ASKING.store(false, Ordering::SeqCst);
            then(&app);
            return;
        };
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
        let mut dialog = app
            .dialog()
            .message(text)
            .title(crate::lang::tr("Quit Regards?"))
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                crate::lang::tr("Quit").into(),
                crate::lang::tr("Keep running").into(),
            ));
        if let Some(window) = app
            .get_webview_window("main")
            .filter(|window| window.is_visible().unwrap_or(false))
        {
            dialog = dialog.parent(&window);
        }
        let asker = app.clone();
        dialog.show(move |quit| {
            ASKING.store(false, Ordering::SeqCst);
            if quit {
                then(&asker);
            }
        });
    });
}

/// What waits for the daemon; nothing if it does not answer in time, which
/// must not keep Regards from quitting.
async fn waiting(app: &AppHandle) -> DaemonWaitingResult {
    let ask = async {
        let mut client = app.state::<crate::Bridge>().connect().await.ok()?.client;
        client.call(methods::DAEMON_WAITING, Value::Null).await.ok()
    };
    tokio::time::timeout(Duration::from_secs(2), ask)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// "2 messages to send and 1 reminder are waiting. …", or `None` for nothing.
fn waiting_text(waiting: DaemonWaitingResult) -> Option<String> {
    let count =
        |n: u32, one: &'static str, many: &'static str| (n > 0).then(|| crate::lang::count(n as usize, one, many));
    let parts: Vec<String> = [
        count(waiting.sends, "1 message to send", "{count} messages to send"),
        count(waiting.snoozed, "1 snoozed message", "{count} snoozed messages"),
        count(waiting.reminders, "1 reminder", "{count} reminders"),
    ]
    .into_iter()
    .flatten()
    .collect();
    // "1 reminder is waiting", "2 messages to send and 1 reminder are waiting".
    let one_thing = waiting.sends + waiting.snoozed + waiting.reminders == 1;
    let list = match parts.as_slice() {
        [] => return None,
        [one] => one.clone(),
        [rest @ .., last] => crate::lang::tr_with(
            "{first} and {last}",
            &[("first", &rest.join(crate::lang::tr(", "))), ("last", last)],
        ),
    };
    let sentence = if one_thing {
        "{list} is waiting. Regards sends messages and brings mail back only while it runs: after you quit, they wait until you open it again."
    } else {
        "{list} are waiting. Regards sends messages and brings mail back only while it runs: after you quit, they wait until you open it again."
    };
    Some(crate::lang::tr_with(sentence, &[("list", &list)]))
}

/// Register or remove the login item to match the setting. It is written
/// again each time, so it follows the app when it moves or updates.
pub(crate) fn start_at_login(app: &AppHandle, on: bool) {
    if cfg!(debug_assertions) {
        return;
    }
    let launcher = app.autolaunch();
    let result = if on {
        launcher.enable()
    } else {
        match launcher.is_enabled() {
            Ok(true) => launcher.disable(),
            other => other.map(|_| ()),
        }
    };
    if let Err(error) = result {
        crate::applog::app_log!("start at login: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_is_said_in_a_sentence_or_not_at_all() {
        let waiting = |sends, snoozed, reminders| {
            waiting_text(DaemonWaitingResult {
                sends,
                snoozed,
                reminders,
            })
        };
        assert_eq!(waiting(0, 0, 0), None, "nothing to ask about");
        let one = waiting(1, 0, 0).unwrap();
        assert!(one.starts_with("1 message to send is waiting."), "{one}");
        let two = waiting(0, 2, 0).unwrap();
        assert!(two.starts_with("2 snoozed messages are waiting."), "{two}");
        let all = waiting(3, 1, 2).unwrap();
        assert!(
            all.starts_with("3 messages to send, 1 snoozed message and 2 reminders are waiting."),
            "{all}"
        );
    }
}
