//! The Edit menu's plain paste, on macOS: that is where people look for Paste
//! and Match Style (⌘⇧V), and the key it shows is the one Settings ›
//! Shortcuts › Writing gives the command — the keys live in the window, which
//! sends it here ([`menu_paste_key`]) rather than letting the two drift.
//!
//! Elsewhere there is no Edit menu to put it in (the window has no menu bar),
//! so the page answers the key alone, and everything here does nothing.

use std::sync::Mutex;
use tauri::menu::{Menu, MenuEvent, MenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::lang;

/// The item's id: what its menu event is, and what the page listens for.
pub(crate) const PASTE_PLAIN: &str = "paste-plain";

/// The key it starts with, until the page says which one the command has.
const KEY: &str = "CmdOrCtrl+Shift+V";

/// Where it goes in the Edit menu: after Paste, before Select All, where macOS
/// puts it (Tauri's default menu: undo, redo, a separator, cut, copy, paste).
const AFTER_PASTE: usize = 6;

/// The item, kept to retitle it with the language and to follow the key.
#[derive(Default)]
pub(crate) struct Paste(Mutex<Option<MenuItem<Wry>>>);

/// Puts the item in the Edit menu.
pub(crate) fn install(app: &AppHandle) -> tauri::Result<()> {
    let Some(menu) = app.menu() else {
        return Ok(());
    };
    let Some(edit) = edit_menu(&menu)? else {
        return Ok(());
    };
    let item = MenuItem::with_id(app, PASTE_PLAIN, lang::tr("Paste and Match Style"), true, Some(KEY))?;
    edit.insert(&item, AFTER_PASTE)?;
    app.manage(Paste(Mutex::new(Some(item))));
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

/// The item was chosen: the window in front pastes as plain text, as the key
/// would have made it.
pub(crate) fn on_event(app: &AppHandle, event: MenuEvent) {
    if event.id().as_ref() != PASTE_PLAIN {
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

/// The item's text follows the window's language (Settings › General).
pub(crate) fn retitle(app: &AppHandle) {
    let Some(item) = kept(app) else {
        return;
    };
    let _ = item.set_text(lang::tr("Paste and Match Style"));
}

/// The key the command was given, for the item to show and answer to; none
/// when it has no key the menu can take.
#[tauri::command]
pub(crate) fn menu_paste_key(app: AppHandle, accelerator: Option<String>) -> Result<(), String> {
    let Some(item) = kept(&app) else {
        return Ok(());
    };
    item.set_accelerator(accelerator.as_deref())
        .map_err(|error| error.to_string())
}

fn kept(app: &AppHandle) -> Option<MenuItem<Wry>> {
    let paste = app.try_state::<Paste>()?;
    paste.0.lock().expect("never poisoned").clone()
}
