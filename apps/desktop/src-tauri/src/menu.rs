//! The plain paste in two menus: the Edit one, on macOS, where people look for
//! Paste and Match Style (⌘⇧V), and the text's own right-click menu, which is
//! the system's — its cut, copy, paste and select all are only its to do — with
//! this one after them.
//!
//! The key shown is the one Settings › Shortcuts › Writing gives the command:
//! the keys live in the window, which sends it here ([`menu_paste_key`]) rather
//! than letting the two drift.
//!
//! Elsewhere there is no Edit menu to put the item in (the window has no menu
//! bar), so the page answers the key alone; the right-click menu is there all
//! the same.

use std::sync::Mutex;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, Wry};

use crate::lang;

/// The item's id in the Edit menu: what its menu event is, and what the page
/// listens for.
pub(crate) const PASTE_PLAIN: &str = "paste-plain";

/// The same command, in the right-click menu: one id belongs to one item, and
/// both menus are built once and kept.
const PASTE_PLAIN_CONTEXT: &str = "paste-plain-context";

/// The key it starts with, until the page says which one the command has.
const KEY: &str = "CmdOrCtrl+Shift+V";

/// Where it goes in the Edit menu: after Paste, before Select All, where macOS
/// puts it (Tauri's default menu: undo, redo, a separator, cut, copy, paste).
const AFTER_PASTE: usize = 6;

/// The two items, kept to retitle them with the language and to follow the key,
/// and the right-click menu holding the second.
#[derive(Default)]
pub(crate) struct Paste {
    edit: Mutex<Option<MenuItem<Wry>>>,
    context: Mutex<Option<MenuItem<Wry>>>,
    menu: Mutex<Option<Menu<Wry>>>,
}

/// Puts the item in the Edit menu, and builds the text's right-click menu.
pub(crate) fn install(app: &AppHandle) -> tauri::Result<()> {
    let edit = match app.menu() {
        Some(menu) => match edit_menu(&menu)? {
            Some(submenu) => {
                let item = MenuItem::with_id(app, PASTE_PLAIN, lang::tr("Paste and Match Style"), true, Some(KEY))?;
                submenu.insert(&item, AFTER_PASTE)?;
                Some(item)
            }
            None => None,
        },
        None => None,
    };

    // The text's own menu: the system's edit commands, then the plain paste,
    // then the rest. Built here rather than at each right-click: none of it
    // changes but the language and the key.
    let cut = PredefinedMenuItem::cut(app, None)?;
    let copy = PredefinedMenuItem::copy(app, None)?;
    let paste = PredefinedMenuItem::paste(app, None)?;
    let line = PredefinedMenuItem::separator(app)?;
    let all = PredefinedMenuItem::select_all(app, None)?;
    let context = MenuItem::with_id(
        app,
        PASTE_PLAIN_CONTEXT,
        lang::tr("Paste and Match Style"),
        true,
        Some(KEY),
    )?;
    let menu = Menu::with_items(app, &[&cut, &copy, &paste, &context, &line, &all])?;

    app.manage(Paste {
        edit: Mutex::new(edit),
        context: Mutex::new(Some(context)),
        menu: Mutex::new(Some(menu)),
    });
    Ok(())
}

/// The Edit submenu, by the name Tauri's default menu gives it.
fn edit_menu(menu: &Menu<Wry>) -> tauri::Result<Option<Submenu<Wry>>> {
    for item in menu.items()? {
        let Some(submenu) = item.as_submenu() else {
            continue;
        };
        if submenu.text()? == "Edit" {
            return Ok(Some(submenu.clone()));
        }
    }
    Ok(None)
}

/// The text's right-click menu, at the pointer: the window whose text it is
/// (the page says when the text is right-clicked, and focuses it first, so the
/// system's paste goes there and not to whatever field had the focus).
#[tauri::command]
pub(crate) fn editor_menu(window: WebviewWindow) -> Result<(), String> {
    let Some(menu) = kept_menu(window.app_handle()) else {
        return Ok(());
    };
    window.popup_menu(&menu).map_err(|error| error.to_string())
}

/// Either item was chosen: the window in front pastes as plain text, as the key
/// would have made it.
pub(crate) fn on_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    if id != PASTE_PLAIN && id != PASTE_PLAIN_CONTEXT {
        return;
    }
    let Some(window) = app
        .webview_windows()
        .into_values()
        .find(|window| window.is_focused().unwrap_or(false))
    else {
        return;
    };
    let _ = window.emit(PASTE_PLAIN, ());
}

/// The items' words follow the window's language (Settings › General).
pub(crate) fn retitle(app: &AppHandle) {
    let word = lang::tr("Paste and Match Style");
    for item in kept_items(app) {
        let _ = item.set_text(word);
    }
}

/// The key the command was given, for the items to show and answer to; none
/// when it has no key a menu can take.
#[tauri::command]
pub(crate) fn menu_paste_key(app: AppHandle, accelerator: Option<String>) -> Result<(), String> {
    for item in kept_items(&app) {
        item.set_accelerator(accelerator.as_deref())
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn kept_items(app: &AppHandle) -> Vec<MenuItem<Wry>> {
    let Some(paste) = app.try_state::<Paste>() else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for kept in [&paste.edit, &paste.context] {
        if let Some(item) = kept.lock().expect("never poisoned").clone() {
            items.push(item);
        }
    }
    items
}

fn kept_menu(app: &AppHandle) -> Option<Menu<Wry>> {
    let paste = app.try_state::<Paste>()?;
    paste.menu.lock().expect("never poisoned").clone()
}
