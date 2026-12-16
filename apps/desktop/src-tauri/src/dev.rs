//! A development (debug) build is a second app beside the installed one, so
//! the two can run at once. It already keeps its own data folder
//! (`DataDirs`, #413); here it also gets:
//! - **its own identifier**, `app.regards.desktop.dev`, which the one-copy
//!   lock and the WebView's own data (the interface's settings) go by;
//! - **its own name** where a person sees it: "Regards (dev)" in its window's
//!   title and in the tray;
//! - **no hold on the installed app's links**: it takes `regards://` only
//!   while no other program has it ([`may_take_links`]).
//!
//! A release build is left as it is.

use std::path::Path;

/// Added to a debug build's identifier.
const DEV_IDENTIFIER: &str = ".dev";

/// Added to a debug build's name where a person sees it.
const DEV_NAME: &str = " (dev)";

/// Make a debug build's context its own app's (see the module docs).
pub(crate) fn separate<R: tauri::Runtime>(context: &mut tauri::Context<R>) {
    if cfg!(debug_assertions) {
        separate_config(context.config_mut());
    }
}

fn separate_config(config: &mut tauri::Config) {
    config.identifier.push_str(DEV_IDENTIFIER);
    for window in &mut config.app.windows {
        window.title = dev_name(&window.title);
    }
}

/// `name` as a person sees it: "Regards (dev)" from a debug build.
pub(crate) fn named(name: &str) -> String {
    if cfg!(debug_assertions) {
        dev_name(name)
    } else {
        name.to_owned()
    }
}

fn dev_name(name: &str) -> String {
    format!("{name}{DEV_NAME}")
}

/// Whether a debug build may make `scheme`'s links its own: not while
/// another program has them, so the installed app keeps its links.
pub(crate) fn may_take_links(scheme: &str) -> bool {
    let Ok(this) = tauri::utils::platform::current_exe() else {
        return false;
    };
    !taken_elsewhere(scheme, &this)
}

#[cfg(windows)]
fn taken_elsewhere(scheme: &str, this: &Path) -> bool {
    command_taken(win::open_command(scheme).as_deref(), this, Path::exists)
}

/// Whether the open command registered for a scheme (`"C:\…\app.exe"
/// "%1"`) starts another program that is still there. Not this one, and
/// not one that is gone, such as a removed build.
#[cfg(windows)]
fn command_taken(command: Option<&str>, this: &Path, exists: impl Fn(&Path) -> bool) -> bool {
    let Some(program) = command.and_then(program_of) else {
        return false;
    };
    let plain = |path: &str| path.trim_start_matches(r"\\?\").to_lowercase();
    plain(program) != plain(this.to_string_lossy().as_ref()) && exists(Path::new(program))
}

/// The program a command line starts: its first word, quoted or not.
#[cfg(windows)]
fn program_of(command: &str) -> Option<&str> {
    let command = command.trim_start();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command.split_whitespace().next()?,
    };
    (!program.is_empty()).then_some(program)
}

#[cfg(target_os = "linux")]
fn taken_elsewhere(scheme: &str, this: &Path) -> bool {
    let handler = std::process::Command::new("xdg-mime")
        .args(["query", "default", &format!("x-scheme-handler/{scheme}")])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default();
    handler_taken(&handler, this)
}

/// Whether the desktop file that handles a scheme is another program's. A
/// debug build's is the one the deep-link plugin writes, named after the
/// program.
#[cfg(target_os = "linux")]
fn handler_taken(handler: &str, this: &Path) -> bool {
    let ours = this
        .file_name()
        .map(|name| format!("{}-handler.desktop", name.to_string_lossy()));
    !handler.is_empty() && ours.as_deref() != Some(handler)
}

/// Elsewhere (macOS) the system asks the person; a build never takes links itself.
#[cfg(not(any(windows, target_os = "linux")))]
fn taken_elsewhere(_scheme: &str, _this: &Path) -> bool {
    true
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod win {
    use windows_sys::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};

    /// The command that opens `scheme`'s links, as Windows reads it (the
    /// person's own classes over the machine's).
    pub(super) fn open_command(scheme: &str) -> Option<String> {
        let key: Vec<u16> = format!(r"{scheme}\shell\open\command")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut size = 0u32;
        // SAFETY: `key` is a NUL-terminated UTF-16 string that outlives the
        // call; a null value name reads the key's default value, and a null
        // buffer asks only for its size in bytes.
        let error = unsafe {
            RegGetValueW(
                HKEY_CLASSES_ROOT,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if error != 0 || size == 0 {
            return None;
        }
        let mut data = vec![0u16; (size as usize).div_ceil(2)];
        let mut size = (data.len() * 2) as u32;
        // SAFETY: as above; `data` is a buffer of `size` bytes that outlives
        // the call, and the value is written into it.
        let error = unsafe {
            RegGetValueW(
                HKEY_CLASSES_ROOT,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if error != 0 {
            return None;
        }
        let end = data.iter().position(|&unit| unit == 0).unwrap_or(data.len());
        String::from_utf16(&data[..end]).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_debug_build_is_its_own_app_by_identifier_and_name() {
        let mut config: tauri::Config = serde_json::from_value(serde_json::json!({
            "identifier": "app.regards.desktop",
            "app": { "windows": [{ "label": "main", "title": "Regards" }] }
        }))
        .unwrap();
        separate_config(&mut config);
        assert_eq!(config.identifier, "app.regards.desktop.dev");
        assert_eq!(config.app.windows[0].title, "Regards (dev)");
        // Tests are a debug build too.
        assert_eq!(
            named("Regards"),
            if cfg!(debug_assertions) {
                "Regards (dev)"
            } else {
                "Regards"
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_installed_app_keeps_its_links() {
        let this = Path::new(r"E:\regards\target\debug\regards-desktop.exe");
        let there = |_: &Path| true;
        let gone = |_: &Path| false;
        let installed = r#""C:\Users\a\AppData\Local\Regards\regards-desktop.exe" "%1""#;
        assert!(command_taken(Some(installed), this, there), "the installed app's");
        assert!(!command_taken(Some(installed), this, gone), "a program that is gone");
        assert!(!command_taken(None, this, there), "nobody's");
        assert!(!command_taken(Some(""), this, there), "nobody's");
        let ours = r#""\\?\E:\Regards\target\debug\regards-desktop.exe" "%1""#;
        assert!(!command_taken(Some(ours), this, there), "this build's own");
        assert_eq!(program_of(r"C:\Tools\mail.exe %1"), Some(r"C:\Tools\mail.exe"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_installed_app_keeps_its_links() {
        let this = Path::new("/home/a/regards/target/debug/regards-desktop");
        assert!(!handler_taken("", this), "nobody's");
        assert!(
            !handler_taken("regards-desktop-handler.desktop", this),
            "a debug build's"
        );
        assert!(handler_taken("Regards.desktop", this), "the installed app's");
    }
}
