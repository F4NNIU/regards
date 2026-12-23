//! What the `regards` command does on this computer for an agent, around a
//! tool's request (ADR-0023 §1, §8): it reads the Markdown and the files its
//! command line names, and gives Regards their bytes, in parts. The daemon
//! never opens a path an agent names. The MCP server offers none of this:
//! an agent there adds a stored message's file with `attach`.

use crate::tools::{self, Links, Outcome, Tool};
use regards_core::encoding::base64;
use regards_core::paths::DataDirs;
use regards_ipc::Client;
use regards_ipc::protocol::{DraftAddFileParams, DraftCopyFileParams, MAX_FILE_PART, codes, methods};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// The most a draft's files may weigh, as Regards counts them: more is
/// refused here, before anything is made.
const MAX_FILES: u64 = 25 * 1024 * 1024;

/// The longest origin Regards takes: a longer path keeps its end.
const MAX_ORIGIN: usize = 1024;

/// A file read here, to put on a draft.
#[derive(Debug, Clone, PartialEq, Eq)]
struct File {
    name: String,
    /// The path it was read from, as shown to the person; none for standard input.
    origin: Option<String>,
    data: Vec<u8>,
}

/// What the command line asks of this computer for one tool, taken out of
/// its arguments.
#[derive(Debug, Default)]
pub(crate) struct Local {
    /// Stored messages' files: the message, and the file's place in it.
    copies: Vec<(i64, i64)>,
    files: Vec<File>,
}

impl Local {
    fn is_empty(&self) -> bool {
        self.copies.is_empty() && self.files.is_empty()
    }
}

/// Why what the command line names cannot be done: an error code, as the
/// daemon's are, and what to say.
#[derive(Debug)]
pub(crate) struct Refused {
    pub code: i32,
    pub message: String,
}

impl Refused {
    pub(crate) fn outcome(self) -> Outcome {
        Outcome::Failed {
            code: self.code,
            message: self.message,
            data: None,
        }
    }
}

impl From<String> for Refused {
    fn from(message: String) -> Self {
        Self {
            code: codes::INVALID_PARAMS,
            message,
        }
    }
}

impl From<&str> for Refused {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// Take a tool's command-line-only arguments out of `args` and read what
/// they name: the Markdown goes back into `args` as `markdown`, the files
/// are returned. `stdin` reads standard input, once at most.
pub(crate) fn take(
    tool: &Tool,
    args: &mut Map<String, Value>,
    dirs: &DataDirs,
    stdin: impl FnOnce() -> std::io::Result<Vec<u8>>,
) -> Result<Local, Refused> {
    let mut given = |name: &str| {
        tool.params
            .iter()
            .any(|param| param.cli_only && param.name == name)
            .then(|| args.remove(name))
            .flatten()
    };
    let markdown_file = given("markdown_file");
    let paths = [given("attach"), given("paths")];
    let stream = given("attach_stream").or_else(|| given("stream"));
    let copies = given("attach_from");

    // `--markdown -`, for the tools whose Markdown can come from here.
    let from_stdin = tool
        .params
        .iter()
        .any(|param| param.cli_only && param.name == "markdown_file")
        && args.get("markdown").and_then(Value::as_str) == Some("-");
    if from_stdin && stream.is_some() {
        return Err("standard input gives one thing: the Markdown or a file, not both".into());
    }
    let mut stdin = Some(stdin);
    let mut read_stdin = || -> Result<Vec<u8>, String> {
        let read = stdin.take().ok_or("standard input is read only once")?;
        read().map_err(|error| format!("standard input: {error}"))
    };
    if let Some(path) = markdown_file {
        if args.get("markdown").is_some_and(|markdown| !markdown.is_null()) {
            return Err("give markdown or markdown_file, not both".into());
        }
        let path = path.as_str().ok_or("markdown_file: a path")?;
        let (_, data) = read(path, dirs)?;
        let text = String::from_utf8(data).map_err(|_| format!("{path}: not UTF-8 text"))?;
        args.insert("markdown".into(), json!(text));
    } else if from_stdin {
        let text = String::from_utf8(read_stdin()?).map_err(|_| "standard input: not UTF-8 text")?;
        args.insert("markdown".into(), json!(text));
    }

    let mut local = Local::default();
    for path in paths.into_iter().flatten() {
        let paths: Vec<&str> = match &path {
            Value::Array(paths) => paths.iter().filter_map(Value::as_str).collect(),
            Value::String(path) => vec![path],
            _ => return Err("attach: paths".into()),
        };
        for path in paths {
            let (found, data) = read(path, dirs)?;
            let name = found
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_owned());
            local.files.push(File {
                name,
                origin: Some(at_most(shown(&found), MAX_ORIGIN)),
                data,
            });
        }
    }
    if let Some(name) = stream {
        let name = name
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .ok_or("say the file's name")?;
        let data = read_stdin()?;
        if data.len() as u64 > MAX_FILES {
            return Err(too_large("standard input"));
        }
        local.files.push(File {
            name: name.to_owned(),
            origin: None,
            data,
        });
    }
    if local.files.iter().map(|file| file.data.len() as u64).sum::<u64>() > MAX_FILES {
        return Err(too_large("these files together"));
    }
    if let Some(Value::Array(pairs)) = copies {
        for pair in pairs {
            match pair.as_array().map(Vec::as_slice) {
                Some([message, file]) => match (message.as_i64(), file.as_i64()) {
                    (Some(message), Some(file)) => local.copies.push((message, file)),
                    _ => return Err("attach_from: a message's id, then a file's place".into()),
                },
                _ => return Err("attach_from: a message's id, then a file's place".into()),
            }
        }
    }
    Ok(local)
}

/// What comes on standard input, up to a byte more than a draft can carry.
pub(crate) fn stdin() -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    std::io::stdin().lock().take(MAX_FILES + 1).read_to_end(&mut data)?;
    Ok(data)
}

/// A file named on the command line: where it is, and its bytes. Not one
/// in Regards' own data folder, nor more than a draft can carry.
fn read(path: &str, dirs: &DataDirs) -> Result<(std::path::PathBuf, Vec<u8>), Refused> {
    let found = std::fs::canonicalize(path).map_err(|error| Refused {
        code: if error.kind() == std::io::ErrorKind::NotFound {
            codes::NOT_FOUND
        } else {
            codes::INVALID_PARAMS
        },
        message: format!("{path}: {error}"),
    })?;
    if std::fs::canonicalize(dirs.data()).is_ok_and(|own| found.starts_with(own)) {
        return Err(Refused {
            code: codes::FORBIDDEN,
            message: format!("{path}: a file in Regards' own data folder is not sent"),
        });
    }
    let meta = std::fs::metadata(&found).map_err(|error| format!("{path}: {error}"))?;
    if !meta.is_file() {
        return Err(format!("{path}: not a file").into());
    }
    if meta.len() > MAX_FILES {
        return Err(too_large(path));
    }
    let mut data = Vec::new();
    std::fs::File::open(&found)
        .and_then(|file| file.take(MAX_FILES + 1).read_to_end(&mut data))
        .map_err(|error| format!("{path}: {error}"))?;
    // It may have grown since.
    if data.len() as u64 > MAX_FILES {
        return Err(too_large(path));
    }
    Ok((found, data))
}

fn too_large(what: &str) -> Refused {
    Refused {
        code: codes::TOO_LARGE,
        message: format!("{what}: more than the 25 MB a draft's files can be"),
    }
}

/// A path as people write it: on Windows, without the `\\?\` that
/// [`std::fs::canonicalize`] puts before it.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    text.strip_prefix(r"\\?\").map_or_else(|| text.clone(), str::to_owned)
}

/// `text` in at most `max` bytes: whole if it fits, else `…` and its end.
fn at_most(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - (max - '…'.len_utf8());
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

/// Run a tool, with what the command line asked of this computer: the
/// stored messages' files and this computer's files go on its draft once
/// it has one (`write`, `reply`, `forward`) or on the one it names (`attach`).
pub(crate) async fn run(client: &mut Client, tool: &Tool, args: &Map<String, Value>, local: Local) -> Outcome {
    // `attach` with only files from here asks nothing else.
    let only_from_here = tool.name == "attach" && !args.contains_key("from_message") && !args.contains_key("file");
    let first = if only_from_here {
        if local.is_empty() {
            return invalid("say which files: paths, stream, or from_message and file".into());
        }
        None
    } else {
        match tools::run(client, tool, args).await {
            Outcome::Done(result) => Some(result),
            other => return other,
        }
    };
    if local.is_empty() {
        return Outcome::Done(first.unwrap_or(Value::Null));
    }
    let draft_id = match &first {
        Some(result) if tool.name != "attach" => result["id"].as_i64(),
        _ => args.get("draft_id").and_then(Value::as_i64),
    };
    let Some(draft_id) = draft_id else {
        return invalid("no draft to put the files on".into());
    };
    let made = tool.name != "attach";
    match put(client, draft_id, local).await {
        Ok(last) => Outcome::Done(merged(first, last)),
        Err((what, added, failed)) => {
            let Outcome::Failed { code, message, .. } = failed else {
                return failed;
            };
            let mut said = if made {
                format!("Draft {draft_id} was made, but {what} could not be added: {message}")
            } else {
                format!("{what} could not be added to draft {draft_id}: {message}")
            };
            if !added.is_empty() {
                said.push_str(&format!(" (on it already: {})", added.join(", ")));
            }
            Outcome::Failed {
                code,
                message: said,
                data: Some(json!({ "draft_id": draft_id, "added": added })),
            }
        }
    }
}

fn invalid(message: String) -> Outcome {
    Outcome::Failed {
        code: codes::INVALID_PARAMS,
        message,
        data: None,
    }
}

/// Put the files on a draft, stored messages' first: the draft as it then
/// is. If one fails: which, what went on before it, and why.
async fn put(client: &mut Client, draft_id: i64, local: Local) -> Result<Value, (String, Vec<String>, Outcome)> {
    let mut added = Vec::new();
    let mut last = Value::Null;
    for (message_id, index) in local.copies {
        let what = format!("file {index} of message {message_id}");
        let Ok(index) = u32::try_from(index) else {
            return Err((what, added, invalid("a file's place counts from 0".into())));
        };
        let params = DraftCopyFileParams {
            draft_id,
            message_id,
            index,
        };
        match client.call::<_, Value>(methods::DRAFT_COPY_FILE, params).await {
            Ok(draft) => last = draft,
            Err(error) => return Err((what, added, tools::failure(error))),
        }
        added.push(what);
    }
    for file in local.files {
        match upload(client, draft_id, &file).await {
            Ok(draft) => last = draft,
            Err(failed) => return Err((file.name, added, failed)),
        }
        added.push(file.name);
    }
    Ok(last)
}

/// Send one file's bytes, in parts of at most [`MAX_FILE_PART`]: the draft,
/// once the last part put the file on it.
async fn upload(client: &mut Client, draft_id: i64, file: &File) -> Result<Value, Outcome> {
    let sha256 = hex(&Sha256::digest(&file.data));
    let size = file.data.len() as u64;
    let mut offset = 0;
    // An empty file is one empty part.
    loop {
        let end = (offset + MAX_FILE_PART).min(file.data.len());
        let part = &file.data[offset..end];
        let params = DraftAddFileParams {
            draft_id,
            name: file.name.clone(),
            size,
            sha256: sha256.clone(),
            origin: file.origin.clone(),
            offset: offset as u64,
            data: base64(part),
            part_sha256: hex(&Sha256::digest(part)),
        };
        let mut result: Value = client
            .call(methods::DRAFT_ADD_FILE, params)
            .await
            .map_err(tools::failure)?;
        if result["received"].as_u64() != Some(end as u64) {
            return Err(Outcome::Failed {
                code: codes::INTERNAL_ERROR,
                message: format!("Regards has {} bytes of it, not {end}", result["received"]),
                data: None,
            });
        }
        if end == file.data.len() {
            return match result.get_mut("draft").map(Value::take) {
                Some(draft) if draft.is_object() => Ok(draft),
                _ => Err(Outcome::Failed {
                    code: codes::INTERNAL_ERROR,
                    message: "Regards did not say it is on the draft".into(),
                    data: None,
                }),
            };
        }
        offset = end;
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The draft as the last request left it, shaped for agents, with what only
/// the tool's own answer had (its `context`) kept.
fn merged(first: Option<Value>, last: Value) -> Value {
    let mut last = tools::shape(last, Links::Drafts);
    if let (Some(Value::Object(first)), Value::Object(fields)) = (first, &mut last) {
        for (key, value) in first {
            fields.entry(key).or_insert(value);
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str) -> &'static Tool {
        tools::find(name).unwrap()
    }

    fn args(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    fn no_stdin() -> std::io::Result<Vec<u8>> {
        panic!("standard input is not read")
    }

    #[test]
    fn files_and_markdown_named_here_are_read_here() {
        let data = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(data.path());
        let elsewhere = tempfile::tempdir().unwrap();
        let report = elsewhere.path().join("report.pdf");
        std::fs::write(&report, b"%PDF-1.7\n").unwrap();
        let note = elsewhere.path().join("note.md");
        std::fs::write(&note, "**Hello**\n").unwrap();

        let mut given = args(json!({
            "account_id": "a1",
            "markdown_file": note.to_str().unwrap(),
            "attach": [report.to_str().unwrap()],
            "attach_from": [[42, 0], [43, 1]],
        }));
        let local = take(tool("write"), &mut given, &dirs, no_stdin).unwrap();
        assert_eq!(
            given,
            args(json!({ "account_id": "a1", "markdown": "**Hello**\n" })),
            "the tool's own arguments are left, with the Markdown"
        );
        assert_eq!(local.copies, vec![(42, 0), (43, 1)]);
        assert_eq!(local.files.len(), 1);
        assert_eq!(local.files[0].name, "report.pdf");
        assert_eq!(local.files[0].data, b"%PDF-1.7\n");
        let origin = local.files[0].origin.clone().unwrap();
        assert!(
            origin.ends_with("report.pdf") && !origin.starts_with(r"\\?\"),
            "{origin}"
        );

        // Standard input: the Markdown, or a file of a given name.
        let mut given = args(json!({ "message_id": 4, "markdown": "-" }));
        let local = take(tool("reply"), &mut given, &dirs, || Ok(b"Thanks!".to_vec())).unwrap();
        assert!(local.is_empty());
        assert_eq!(given["markdown"], "Thanks!");
        let mut given = args(json!({ "draft_id": 4, "stream": "notes.txt" }));
        let local = take(tool("attach"), &mut given, &dirs, || Ok(b"one\ntwo\n".to_vec())).unwrap();
        assert_eq!(given, args(json!({ "draft_id": 4 })));
        assert_eq!(
            local.files,
            vec![File {
                name: "notes.txt".into(),
                origin: None,
                data: b"one\ntwo\n".to_vec(),
            }]
        );
    }

    #[test]
    fn what_cannot_be_sent_is_refused_before_anything_is_made() {
        let data = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(data.path());
        std::fs::write(data.path().join("mail.db"), b"SQLite").unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let note = elsewhere.path().join("note.md");
        std::fs::write(&note, "Hi").unwrap();
        let big = elsewhere.path().join("big.bin");
        std::fs::File::create(&big).unwrap().set_len(MAX_FILES + 1).unwrap();
        let half = elsewhere.path().join("half.bin");
        std::fs::File::create(&half)
            .unwrap()
            .set_len(MAX_FILES / 2 + 1)
            .unwrap();
        let refused = |value: Value, stdin: &'static [u8]| {
            take(tool("write"), &mut args(value), &dirs, || Ok(stdin.to_vec()))
                .unwrap_err()
                .message
        };

        let own = data.path().join("mail.db");
        let code = |value: Value| take(tool("write"), &mut args(value), &dirs, no_stdin).unwrap_err().code;
        assert_eq!(code(json!({ "attach": [own.to_str().unwrap()] })), codes::FORBIDDEN);
        let missing = elsewhere.path().join("missing.pdf");
        assert_eq!(code(json!({ "attach": [missing.to_str().unwrap()] })), codes::NOT_FOUND);
        assert_eq!(code(json!({ "attach": [big.to_str().unwrap()] })), codes::TOO_LARGE);
        assert!(refused(json!({ "attach": [own.to_str().unwrap()] }), b"").contains("Regards' own data folder"));
        // However it is named.
        let around = data
            .path()
            .join("..")
            .join(data.path().file_name().unwrap())
            .join("mail.db");
        assert!(refused(json!({ "attach": [around.to_str().unwrap()] }), b"").contains("own data folder"));
        assert!(refused(json!({ "markdown_file": own.to_str().unwrap() }), b"").contains("own data folder"));
        let folder = elsewhere.path().to_str().unwrap();
        assert!(refused(json!({ "attach": [folder] }), b"").ends_with("not a file"));
        assert!(refused(json!({ "attach": [missing.to_str().unwrap()] }), b"").starts_with(missing.to_str().unwrap()));
        assert!(refused(json!({ "attach": [big.to_str().unwrap()] }), b"").contains("25 MB"));
        let both = [half.to_str().unwrap(), half.to_str().unwrap()];
        assert!(refused(json!({ "attach": both }), b"").starts_with("these files together"));
        assert!(
            refused(
                json!({ "markdown": "Hi", "markdown_file": note.to_str().unwrap() }),
                b""
            )
            .contains("not both")
        );
        assert!(refused(json!({ "markdown": "-", "attach_stream": "a.txt" }), b"x").contains("one thing"));
        assert!(refused(json!({ "markdown": "-" }), b"\xff").contains("not UTF-8"));
        assert!(refused(json!({ "attach_stream": " " }), b"x").contains("name"));
    }

    #[test]
    fn the_draft_is_the_last_answer_with_the_tool_s_context() {
        let first = json!({ "id": 7, "subject": "Plans", "attachments": [], "context": { "voice": "Brief." } });
        let last =
            json!({ "id": 7, "subject": "Plans", "attachments": [{ "id": 1, "name": "a.pdf" }], "updated_at": 0 });
        let merged = merged(Some(first), last);
        assert_eq!(merged["attachments"][0]["name"], "a.pdf");
        assert_eq!(merged["context"]["voice"], "Brief.");
        assert_eq!(merged["updated_at"], "1970-01-01T00:00:00.000Z", "shaped for agents");
        assert_eq!(merged["link"], "regards://draft/7");
        assert_eq!(
            shown(Path::new(r"\\?\C:\Users\ada\report.pdf")),
            r"C:\Users\ada\report.pdf"
        );
        assert_eq!(shown(Path::new(r"\\?\UNC\server\share\a.pdf")), r"\\server\share\a.pdf");
        assert_eq!(shown(Path::new("/home/ada/a.pdf")), "/home/ada/a.pdf");
        assert_eq!(at_most("/home/ada/a.pdf".into(), 1024), "/home/ada/a.pdf");
        let deep = format!("/{}/é/report.pdf", "d".repeat(2000));
        let kept = at_most(deep, MAX_ORIGIN);
        assert!(kept.len() <= MAX_ORIGIN && kept.starts_with('…') && kept.ends_with("/é/report.pdf"));
    }
}
