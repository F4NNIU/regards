//! Files added to drafts by their bytes, and copied from stored messages
//! (ADR-0023 §8–§10).
//!
//! The daemon never opens a path an agent names: the `regards` process the
//! agent started reads the file and sends its bytes, in parts, each with its
//! SHA-256. The parts wait in the connection's memory; with the last one the
//! whole file's SHA-256 is checked, and the file is kept in `blobs/` and put
//! on the draft. A connection that closes drops what it had not finished.
//!
//! A file an agent adds, sent or copied, is flagged with where it came from:
//! its draft's send then waits for the person (§9).

use crate::State;
use crate::compose::{self, MAX_ATTACHMENTS};
use regards_core::invisible;
use regards_ipc::protocol::{
    DraftAddFileParams, DraftAddFileResult, DraftCopyFileParams, DraftDetachParams, FileOrigin, MAX_FILE_PART,
    RpcError, codes,
};
use regards_store::StoreError;
use regards_store::drafts;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// The bytes agents may upload to one draft, files taken off since
/// included (§10): a few full messages' worth, not a way to fill the disk.
pub(crate) const UPLOAD_QUOTA: u64 = 4 * MAX_ATTACHMENTS;

/// The longest origin an agent may give: a path, not a document.
const MAX_ORIGIN: usize = 1024;

/// What one connection is uploading, by draft and the file's SHA-256.
#[derive(Default)]
pub(crate) struct Uploads(HashMap<(i64, String), Upload>);

struct Upload {
    name: String,
    size: u64,
    origin: Option<String>,
    data: Vec<u8>,
}

impl Uploads {
    /// The bytes held for unfinished files.
    fn held(&self) -> u64 {
        self.0.values().map(|upload| upload.data.len() as u64).sum()
    }
}

/// `draft.add_file`: one part of a file; the last one puts it on the draft,
/// and gives the file as the agents' activity keeps it. `by_person`: the
/// app's, which is not flagged nor counted.
pub(crate) async fn add(
    state: &State,
    uploads: &mut Uploads,
    params: DraftAddFileParams,
    by_person: bool,
) -> Result<(Value, Option<Value>), RpcError> {
    let sha256 = hash_param(&params.sha256, "sha256")?;
    let part_sha256 = hash_param(&params.part_sha256, "part_sha256")?;
    if params.size > MAX_ATTACHMENTS {
        return Err(too_large());
    }
    if params.origin.as_ref().is_some_and(|origin| origin.len() > MAX_ORIGIN) {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("origin can be at most {MAX_ORIGIN} bytes"),
        ));
    }
    // Base64 is a third larger than what it carries.
    if params.data.len() > MAX_FILE_PART / 3 * 4 + 8 {
        return Err(RpcError::new(
            codes::TOO_LARGE,
            format!("send the file in parts of at most {} MiB", MAX_FILE_PART / 1024 / 1024),
        ));
    }
    let part = regards_core::encoding::base64_decode(&params.data)
        .ok_or_else(|| RpcError::new(codes::INVALID_PARAMS, "the part's data is not base64"))?;
    if part.len() > MAX_FILE_PART {
        return Err(RpcError::new(
            codes::TOO_LARGE,
            format!("send the file in parts of at most {} MiB", MAX_FILE_PART / 1024 / 1024),
        ));
    }
    if hex(&Sha256::digest(&part)) != part_sha256 {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "this part's bytes do not match its SHA-256: send it again",
        ));
    }
    let draft_id = params.draft_id;
    let key = (draft_id, sha256.clone());
    if params.offset == 0 {
        // A file sent from its start again begins anew.
        uploads.0.remove(&key);
        check_room(state, draft_id, params.size, !by_person).await?;
        if uploads.held() + params.size > MAX_ATTACHMENTS {
            return Err(RpcError::new(
                codes::TOO_LARGE,
                "too many files are being sent at once: finish one first",
            ));
        }
        uploads.0.insert(
            key.clone(),
            Upload {
                name: params.name.clone(),
                size: params.size,
                origin: params.origin.clone(),
                data: Vec::with_capacity(params.size as usize),
            },
        );
    }
    let Some(upload) = uploads.0.get_mut(&key) else {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "no file with that SHA-256 is being sent to this draft: start at offset 0",
        ));
    };
    if upload.name != params.name || upload.size != params.size || upload.origin != params.origin {
        uploads.0.remove(&key);
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "a part's name, size or origin differs from the first part's: start again at offset 0",
        ));
    }
    if upload.data.len() as u64 != params.offset {
        let mut error = RpcError::new(
            codes::INVALID_PARAMS,
            format!("the next part starts at offset {}", upload.data.len()),
        );
        error.data = Some(json!({ "received": upload.data.len() }));
        return Err(error);
    }
    if upload.data.len() + part.len() > upload.size as usize {
        uploads.0.remove(&key);
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "more bytes came than the file's size: start again at offset 0",
        ));
    }
    upload.data.extend_from_slice(&part);
    let received = upload.data.len() as u64;
    if received < upload.size {
        return Ok((json!(DraftAddFileResult { received, draft: None }), None));
    }
    let upload = uploads.0.remove(&key).expect("found just now");
    if hex(&Sha256::digest(&upload.data)) != sha256 {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "the file's bytes do not match its SHA-256: send it again",
        ));
    }
    let origin = FileOrigin::Upload {
        said: upload.origin.as_deref().map(invisible::strip),
    };
    let kept = File {
        name: upload.name,
        data: upload.data,
        origin: (!by_person).then_some(origin),
        uploaded: true,
    };
    let (draft, added) = keep(state, draft_id, kept, by_person).await?;
    Ok((json!({ "received": received, "draft": draft }), Some(added)))
}

/// `draft.copy_file`: a stored message's file onto a draft of its account;
/// the draft, and the file as the agents' activity keeps it.
pub(crate) async fn copy(
    state: &State,
    params: DraftCopyFileParams,
    by_person: bool,
) -> Result<(Value, Value), RpcError> {
    let (draft_id, message_id) = (params.draft_id, params.message_id);
    let (message_account, draft_account) = state
        .store
        .read(move |conn| {
            let message = regards_store::messages::get(conn, message_id)?;
            let account = match message {
                Some(message) => {
                    regards_store::mailboxes::get(conn, message.mailbox_id)?.map(|mailbox| mailbox.account_id)
                }
                None => None,
            };
            Ok((account, drafts::get(conn, draft_id)?.map(|draft| draft.account_id)))
        })
        .await
        .map_err(crate::session::internal)?;
    let message_account = message_account.ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such message"))?;
    let draft_account = draft_account.ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such draft"))?;
    if message_account != draft_account {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "the message and the draft are of different accounts",
        ));
    }
    let file = crate::attachments::file(state, message_id, params.index).await?;
    check_room(state, draft_id, file.data.len() as u64, false).await?;
    let kept = File {
        name: file.name,
        data: file.data,
        origin: (!by_person).then_some(FileOrigin::Message { message_id }),
        uploaded: false,
    };
    keep(state, draft_id, kept, by_person).await
}

/// A file to put on a draft.
struct File {
    /// As given: cleaned before it is kept.
    name: String,
    data: Vec<u8>,
    /// Where from, when an agent adds it.
    origin: Option<FileOrigin>,
    /// Its bytes came from the caller, and count towards the draft's quota.
    uploaded: bool,
}

/// Keep a file in `blobs/` and put it on the draft: the draft, and the file
/// as the agents' activity keeps it (its name, size, type, SHA-256 and
/// origin).
async fn keep(state: &State, draft_id: i64, file: File, by_person: bool) -> Result<(Value, Value), RpcError> {
    let name = clean_name(&file.name);
    let mime = regards_core::attachment::sent_type(&name, &file.data).to_owned();
    let size = file.data.len() as u64;
    let blobs = state.blobs.clone();
    let data = file.data;
    // Its key is its SHA-256.
    let hash = tokio::task::spawn_blocking(move || blobs.put(&data))
        .await
        .map_err(crate::session::internal)?
        .map_err(crate::session::internal)?;
    let added = json!({
        "name": name,
        "size": size,
        "mime": mime,
        "sha256": hash,
        "origin": file.origin,
    });
    let origin = file
        .origin
        .map(|origin| serde_json::to_string(&origin).expect("an origin always serializes"));
    put_on(state, draft_id, (hash, name, mime, size), origin, file.uploaded).await?;
    Ok((compose::view(state, draft_id, by_person).await?, added))
}

/// `draft.detach` for an agent: only a file an agent added.
pub(crate) async fn detach_for_agent(state: &State, params: DraftDetachParams) -> Result<Value, RpcError> {
    let (draft_id, attachment_id) = (params.draft_id, params.attachment_id);
    let refused = state
        .store
        .write(move |tx| {
            let files = drafts::attachments(tx, draft_id)?;
            Ok(match files.iter().find(|file| file.id == attachment_id) {
                None => Some(RpcError::new(codes::NOT_FOUND, "no such attachment")),
                Some(file) if file.agent_origin.is_none() => Some(RpcError::new(
                    codes::FORBIDDEN,
                    "an agent can take off only files an agent added; the person added this one",
                )),
                Some(_) => {
                    drafts::detach(tx, draft_id, attachment_id)?;
                    None
                }
            })
        })
        .await
        .map_err(compose::conflict)?
        .value;
    if let Some(refused) = refused {
        return Err(refused);
    }
    compose::view(state, draft_id, false).await
}

/// Whether `size` more bytes fit on the draft: the per-message limit, and,
/// `counted` (an agent's upload), the draft's quota. Asked again in the
/// write that puts the file on.
async fn check_room(state: &State, draft_id: i64, size: u64, counted: bool) -> Result<(), RpcError> {
    let room = state
        .store
        .read(move |conn| room(conn, draft_id, size, counted))
        .await
        .map_err(crate::session::internal)?;
    room.map_err(|refused| refused.error())
}

/// Why a file does not fit on a draft.
#[derive(Debug)]
enum Refused {
    NoDraft,
    TooLarge,
    Quota,
}

impl Refused {
    fn error(self) -> RpcError {
        match self {
            Refused::NoDraft => RpcError::new(codes::NOT_FOUND, "no such draft"),
            Refused::TooLarge => too_large(),
            Refused::Quota => RpcError::new(
                codes::TOO_LARGE,
                format!(
                    "agents have sent {} MB of files to this draft, the most they may: make a new draft",
                    UPLOAD_QUOTA / 1024 / 1024
                ),
            ),
        }
    }
}

fn room(
    conn: &rusqlite::Connection,
    draft_id: i64,
    size: u64,
    counted: bool,
) -> Result<Result<(), Refused>, StoreError> {
    let Some(uploaded) = drafts::agent_uploaded(conn, draft_id)? else {
        return Ok(Err(Refused::NoDraft));
    };
    let attached: u64 = drafts::attachments(conn, draft_id)?.iter().map(|file| file.size).sum();
    if attached + size > MAX_ATTACHMENTS {
        return Ok(Err(Refused::TooLarge));
    }
    if counted && uploaded + size > UPLOAD_QUOTA {
        return Ok(Err(Refused::Quota));
    }
    Ok(Ok(()))
}

/// Put a kept file on the draft, flagged with `origin` when an agent added
/// it; `uploaded`: its bytes count towards the draft's quota.
async fn put_on(
    state: &State,
    draft_id: i64,
    file: (String, String, String, u64),
    origin: Option<String>,
    uploaded: bool,
) -> Result<(), RpcError> {
    let refused = state
        .store
        .write(move |tx| {
            let (hash, name, mime, size) = &file;
            if let Err(refused) = room(tx, draft_id, *size, uploaded && origin.is_some())? {
                return Ok(Some(refused));
            }
            let file = (hash.as_str(), name.as_str(), mime.as_str(), *size);
            match &origin {
                Some(origin) => drafts::attach_by_agent(tx, draft_id, file, origin, uploaded)?,
                None => drafts::attach(tx, draft_id, file.0, file.1, file.2, file.3)?,
            };
            Ok(None)
        })
        .await
        .map_err(compose::conflict)?
        .value;
    match refused {
        Some(refused) => Err(refused.error()),
        None => Ok(()),
    }
}

/// A file's name as the recipients see it: no hidden characters (§4), no
/// folders, no control characters.
fn clean_name(name: &str) -> String {
    regards_core::compose::file_name(&invisible::strip(name))
}

/// A SHA-256 given in hex, lowercased.
fn hash_param(value: &str, field: &str) -> Result<String, RpcError> {
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(value.to_ascii_lowercase())
    } else {
        Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("{field} must be a SHA-256 in hex (64 characters)"),
        ))
    }
}

fn too_large() -> RpcError {
    RpcError::new(
        codes::TOO_LARGE,
        format!(
            "attachments are limited to {} MB per message, which most mail servers accept",
            MAX_ATTACHMENTS / 1024 / 1024
        ),
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_folders_and_hidden_characters() {
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("C:\\Users\\me\\report.pdf"), "report.pdf");
        // Right-to-left override: "invoice\u{202e}fdp.exe" shows as "invoiceexe.pdf".
        assert_eq!(clean_name("invoice\u{202e}fdp.exe"), "invoicefdp.exe");
        assert_eq!(clean_name("re\u{200b}port\u{e0041}.pdf"), "report.pdf");
        assert_eq!(clean_name("\u{200b}"), "attachment");
    }

    #[test]
    fn hashes_are_64_hex_characters() {
        let hash = "AB".repeat(32);
        assert_eq!(hash_param(&hash, "sha256").unwrap(), "ab".repeat(32));
        assert!(hash_param("abc", "sha256").is_err());
        assert!(hash_param(&"zz".repeat(32), "sha256").is_err());
    }
}
