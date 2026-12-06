import { invoke } from "@tauri-apps/api/core";

/**
 * The text's own right-click menu, from Rust: the system's cut, copy, paste and
 * select all, with the plain paste after them.
 *
 * It has to come from Rust. An HTML menu could not cut or paste — the
 * clipboard is not the page's to write, nor to read but as text (paste.ts) —
 * and the system's own items are the only ones that reach the text being
 * written in.
 *
 * The promise settles once the menu has closed (it is a system menu: the call
 * returns when it is done).
 */
export function showEditorMenu(): Promise<void> {
  try {
    return invoke("editor_menu").then(
      () => undefined,
      () => undefined,
    );
  } catch {
    // No Rust behind the page, as in the browser preview: the click does nothing.
    return Promise.resolve();
  }
}
