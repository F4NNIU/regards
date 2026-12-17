//! The folders every account needs: Sent, Drafts, Trash, Archive and Junk
//! ([`regards_core::mailbox::FILED`]). A new mailbox on some servers has only INBOX and Spam (new
//! Infomaniak mailboxes do): a message sent from it kept no copy anywhere,
//! and Delete and Archive were refused. So after each folder list, a folder
//! the account lacks is made on the server, under the name its provider
//! uses, and the list is read again: the folder takes its role by that name.
//!
//! Each is tried once per account while the daemon runs, so a server that
//! refuses is not asked at every sync. Its answer is kept for Settings; a
//! sent message's copy, and the person, can ask again.
//!
//! Settings › Accounts › Folders shows which folder each one is, and lets the
//! person choose another (`mailbox.roles`, `mailbox.set_role`) or ask the
//! server again (`mailbox.make_role`). `ui` only.

use crate::{State, folders, sync};
use regards_core::mailbox::{FILED, Role, missing_roles};
use regards_imap::{ImapError, Session, utf7};
use regards_ipc::protocol::{
    AccountRef, MailboxRoleParams, MailboxRoleView, MailboxRolesResult, MailboxSetRoleParams, RpcError, codes,
};
use regards_store::mailboxes::{self, Mailbox, Reconciled};
use regards_store::{StoreError, accounts};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Default)]
pub(crate) struct SpecialFolders {
    /// Per account and role, how the last try to make its folder ended:
    /// `None` made, `Some` why the server refused.
    tried: Mutex<HashMap<(String, Role), Option<String>>>,
}

impl SpecialFolders {
    /// Why the server would not make the account's folder for `role`, if it refused.
    pub(crate) fn refusal(&self, account_id: &str, role: Role) -> Option<String> {
        self.lock().get(&(account_id.to_owned(), role)).cloned().flatten()
    }

    fn tried(&self, account_id: &str, role: Role) -> bool {
        self.lock().contains_key(&(account_id.to_owned(), role))
    }

    fn note(&self, account_id: &str, role: Role, refusal: Option<String>) {
        self.lock().insert((account_id.to_owned(), role), refusal);
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<(String, Role), Option<String>>> {
        self.tried.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Make the account's missing folders, then read its folder list again.
/// `only`: that role alone, asked again even if the server refused it
/// before. Returns what reading the list again changed, when a folder was
/// made. A refusal is kept, not returned; a connection that fails is.
pub(crate) async fn make_missing(
    state: &State,
    session: &mut Session,
    account_id: &str,
    only: Option<Role>,
) -> Result<Option<Reconciled>, sync::SyncError> {
    let id = account_id.to_owned();
    let (host, folders) = state
        .store
        .read(move |conn| {
            let host = accounts::get(conn, &id)?.map(|account| account.imap.host);
            Ok((host, mailboxes::list(conn, &id)?))
        })
        .await?;
    let host = host.ok_or(sync::SyncError::NoAccount)?;
    let missing: Vec<Role> = missing_roles(folders.iter().filter(|f| f.selectable).map(|f| f.role))
        .into_iter()
        .filter(|role| match only {
            Some(only) => *role == only,
            None => !state.special.tried(account_id, *role),
        })
        .collect();
    if missing.is_empty() {
        return Ok(None);
    }

    let delimiter = folders.iter().find_map(|folder| folder.delimiter).unwrap_or('/');
    let prefix = folders::personal_prefix(&folders, delimiter);
    let mut made = false;
    for role in missing {
        let Some(name) = role.folder_name(&host) else { continue };
        let remote = [prefix.as_slice(), utf7::encode(name).as_bytes()].concat();
        let refusal = if folders
            .iter()
            .any(|folder| folder.remote_name.eq_ignore_ascii_case(&remote))
        {
            // It cannot hold mail, or was chosen for another role.
            Some(format!(
                "there is a folder named “{name}” already, which cannot be used"
            ))
        } else {
            create(session, &remote, delimiter, prefix.is_empty()).await?.err()
        };
        match &refusal {
            None => {
                made = true;
                tracing::info!(account = %account_id, role = role.as_str(), "made the account's missing folder");
            }
            Some(why) => {
                tracing::warn!(account = %account_id, role = role.as_str(), %why, "the server would not make a missing folder");
            }
        }
        state.special.note(account_id, role, refusal);
    }
    // Settings shows what was refused.
    state.feed.bump();
    if !made {
        return Ok(None);
    }
    Ok(Some(sync::sync_mailbox_list(state, session, account_id).await?))
}

/// The account's Sent folder, made now if it has none (to keep the copy of a
/// message just sent).
pub(crate) async fn sent_folder(
    state: &State,
    session: &mut Session,
    account_id: &str,
) -> Result<Mailbox, sync::SyncError> {
    make_missing(state, session, account_id, Some(Role::Sent)).await?;
    let id = account_id.to_owned();
    let sent = state
        .store
        .read(move |conn| {
            Ok(mailboxes::list(conn, &id)?
                .into_iter()
                .find(|folder| folder.role == Some(Role::Sent) && folder.selectable))
        })
        .await?;
    sent.ok_or_else(|| sync::SyncError::NoFolder {
        role: Role::Sent.as_str(),
        why: state
            .special
            .refusal(account_id, Role::Sent)
            .unwrap_or_else(|| "it does not list the folder it made".into()),
    })
}

/// CREATE, then SUBSCRIBE so webmail shows it. `Ok(Err)`: the server refused,
/// in its own words. At the top of an account whose folders all live inside
/// INBOX the name is tried there too (Courier, older Cyrus).
async fn create(
    session: &mut Session,
    remote: &[u8],
    delimiter: char,
    top: bool,
) -> Result<Result<(), String>, ImapError> {
    let mut made = session.create_mailbox(remote).await;
    let mut name = remote.to_vec();
    if matches!(made, Err(ImapError::Protocol(_))) && top && delimiter == '.' {
        let inside = [format!("INBOX{delimiter}").as_bytes(), remote].concat();
        if session.create_mailbox(&inside).await.is_ok() {
            made = Ok(());
            name = inside;
        }
    }
    match made {
        Ok(()) => {
            if let Err(error) = session.subscribe_mailbox(&name).await {
                tracing::debug!(%error, "SUBSCRIBE after CREATE refused");
            }
            Ok(Ok(()))
        }
        Err(ImapError::Protocol(refusal)) => Ok(Err(refusal)),
        Err(other) => Err(other),
    }
}

/// `mailbox.roles`: which folder each of Sent, Drafts, Trash, Archive and Junk is.
pub(crate) async fn roles(state: &State, params: AccountRef) -> Result<Value, RpcError> {
    Ok(json!(view(state, &params.account_id).await?))
}

/// `mailbox.set_role`: the folder the person chose for a role, or with no
/// folder the one the server marks or names so again. A folder that is the
/// inbox, cannot hold mail or already is another role is refused.
pub(crate) async fn set_role(state: &State, params: MailboxSetRoleParams) -> Result<Value, RpcError> {
    let role = filed(params.role)?;
    let (account_id, mailbox_id) = (params.account_id.clone(), params.mailbox_id);
    state
        .store
        .write(move |tx| {
            if accounts::get(tx, &account_id)?.is_none() {
                return Err(StoreError::Conflict("no such account".into()));
            }
            let Some(mailbox_id) = mailbox_id else {
                return mailboxes::choose_role(tx, &account_id, role, None);
            };
            let folder = mailboxes::get(tx, mailbox_id)?
                .filter(|folder| folder.account_id == account_id)
                .ok_or_else(|| StoreError::Conflict("no such folder in this account".into()))?;
            if !folder.selectable {
                return Err(StoreError::Conflict("that folder cannot hold mail".into()));
            }
            match folder.role {
                Some(other) if other != role => Err(StoreError::Conflict(format!(
                    "that folder is already the account's {}",
                    other.as_str()
                ))),
                _ => mailboxes::choose_role(tx, &account_id, role, Some(&folder.remote_name)),
            }
        })
        .await
        .map_err(|error| match error {
            StoreError::Conflict(message) => RpcError::new(codes::CONFLICT, message),
            other => crate::session::internal(other),
        })?;
    tracing::info!(account = %params.account_id, role = role.as_str(), chosen = mailbox_id.is_some(), "folder role set");
    Ok(json!(view(state, &params.account_id).await?))
}

/// `mailbox.make_role`: ask the server now to make the account's missing
/// folder for a role, even if it refused before.
pub(crate) async fn make_role(state: &State, params: MailboxRoleParams) -> Result<Value, RpcError> {
    let role = filed(params.role)?;
    view(state, &params.account_id).await?;
    let failed = |error: sync::SyncError| RpcError::new(codes::SYNC_FAILED, error.to_string());
    let mut session = sync::login(state, &params.account_id).await.map_err(failed)?;
    let made = make_missing(state, &mut session, &params.account_id, Some(role)).await;
    session.logout().await;
    made.map_err(failed)?;
    Ok(json!(view(state, &params.account_id).await?))
}

fn filed(role: Role) -> Result<Role, RpcError> {
    if FILED.contains(&role) {
        Ok(role)
    } else {
        Err(RpcError::new(
            codes::INVALID_PARAMS,
            "only Sent, Drafts, Trash, Archive and Junk have a folder to choose",
        ))
    }
}

async fn view(state: &State, account_id: &str) -> Result<MailboxRolesResult, RpcError> {
    let id = account_id.to_owned();
    let found = state
        .store
        .read(move |conn| {
            if accounts::get(conn, &id)?.is_none() {
                return Ok(None);
            }
            Ok(Some((mailboxes::list(conn, &id)?, mailboxes::role_choices(conn, &id)?)))
        })
        .await
        .map_err(crate::session::internal)?;
    let (folders, choices) = found.ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such account"))?;
    let holding = |role: Role| {
        folders
            .iter()
            .find(|folder| folder.role == Some(role) && folder.selectable)
    };
    // What each folder would be without the person's choices.
    let automatic = mailboxes::automatic_roles(&folders);
    let by_itself = |role: Role| {
        folders
            .iter()
            .zip(&automatic)
            .find(|(folder, automatic)| **automatic == Some(role) && folder.selectable)
            .map(|(folder, _)| folder.id)
    };
    let roles = FILED
        .into_iter()
        .map(|role| {
            // Archiving on Gmail moves to All Mail.
            let folder = holding(role).or_else(|| (role == Role::Archive).then(|| holding(Role::All)).flatten());
            MailboxRoleView {
                role,
                mailbox_id: folder.map(|folder| folder.id),
                automatic: by_itself(role).or_else(|| (role == Role::Archive).then(|| by_itself(Role::All)).flatten()),
                chosen: folder.is_some_and(|folder| {
                    choices
                        .iter()
                        .any(|(chosen, remote_name)| *chosen == role && *remote_name == folder.remote_name)
                }),
                refusal: match folder {
                    Some(_) => None,
                    None => state.special.refusal(account_id, role),
                },
            }
        })
        .collect();
    Ok(MailboxRolesResult { roles })
}
