//! The text on the system clipboard, for the composer's plain-text paste
//! (⌘⇧V, Settings › Shortcuts › Writing). A key press gives the page no
//! clipboard data of its own, so the text is read here and handed over, as
//! with the other plugins: the WebView is granted none of the plugin's
//! commands (ADR-0006 §4).

use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt;

/// The clipboard's text, or `None` when it holds none (a picture, a file),
/// which is when the paste does nothing rather than put an empty paragraph in.
/// A read only, and a quick one: nothing is kept.
#[tauri::command]
pub(crate) fn clipboard_text(app: AppHandle) -> Option<String> {
    let text = app.clipboard().read_text().ok()?;
    // Windows hands text back with its closing NUL; take it off.
    Some(text.strip_suffix('\0').unwrap_or(&text).to_owned())
}
