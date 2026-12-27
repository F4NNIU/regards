//! Signatures (ADR-0021): one list for every account, each identity using
//! one as its default. The app manages them. An agent reads the signatures
//! the addresses open to it use, and may suggest a new one, a change, a
//! deletion or another default: a suggestion always waits for the person
//! (a `signature` hold), who may edit it before approving.

use crate::State;
use crate::compose::now_ms;
use crate::holds::About;
use regards_ipc::protocol::{
    RpcError, SignatureAction, SignatureAddress, SignatureListResult, SignatureRef, SignatureSaveParams,
    SignatureSuggestParams, SignatureView, codes,
};
use regards_store::StoreError;
use regards_store::holds::Reason;
use regards_store::identities::{self, Identity};
use regards_store::signatures::{self, BODY_MAX, Fields, HTML_MAX, NAME_MAX, Signature};
use serde_json::{Value, json};
use std::collections::HashSet;

pub(crate) async fn list(state: &State) -> Result<Value, RpcError> {
    let found = state
        .store
        .read(signatures::list)
        .await
        .map_err(crate::session::internal)?;
    Ok(json!(SignatureListResult {
        signatures: found.into_iter().map(view).collect(),
        addresses: Vec::new(),
    }))
}

/// For an agent: the addresses of the accounts in `open`, each with the
/// signature it starts with, and those signatures. Any other signature
/// stays out of its sight.
pub(crate) async fn list_for_agent(state: &State, open: Vec<String>) -> Result<Value, RpcError> {
    let (found, addresses) = state
        .store
        .read(move |conn| {
            let mut addresses = Vec::new();
            for account in &open {
                addresses.extend(
                    identities::list(conn, account)?
                        .into_iter()
                        .map(|identity| SignatureAddress {
                            account_id: identity.account_id,
                            address: identity.email,
                            signature_id: identity.signature_id,
                        }),
                );
            }
            let used: HashSet<i64> = addresses.iter().filter_map(|address| address.signature_id).collect();
            let found: Vec<Signature> = signatures::list(conn)?
                .into_iter()
                .filter(|signature| used.contains(&signature.id))
                .collect();
            Ok((found, addresses))
        })
        .await
        .map_err(crate::session::internal)?;
    Ok(json!(SignatureListResult {
        signatures: found.into_iter().map(view).collect(),
        addresses,
    }))
}

/// A signature's name and text, checked as kept: its HTML sanitised, its
/// text made from the HTML when none is given.
fn fields(name: &str, body: &str, html: Option<&str>) -> Result<Fields, RpcError> {
    let invalid = |message: &str| Err(RpcError::new(codes::INVALID_PARAMS, message));
    // Sanitising slows with the square of how deep the HTML nests: an
    // agent's suggestion is refused before it is parsed, not after.
    if html.is_some_and(regards_core::html::too_complex) {
        return invalid("that signature's formatting is too complex");
    }
    let html = html
        .map(regards_core::html::sanitize_signature)
        .filter(|html| !html.trim().is_empty());
    // With formatting, its text is the editor's (which keeps spaces and line
    // breaks between styled words), or else made from the HTML.
    let body = match &html {
        Some(html) if body.trim().is_empty() => regards_core::html::to_text(html),
        _ => body.to_owned(),
    };
    let fields = Fields {
        name: name.trim().to_owned(),
        body: body.trim_end().to_owned(),
        html,
    };
    if fields.name.is_empty() || fields.body.trim().is_empty() {
        return invalid("a signature needs a name and some text");
    }
    if fields.name.chars().count() > NAME_MAX
        || fields.body.chars().count() > BODY_MAX
        || fields.html.as_ref().is_some_and(|html| html.len() > HTML_MAX)
    {
        return invalid("that name or signature is too long");
    }
    Ok(fields)
}

pub(crate) async fn save(state: &State, params: SignatureSaveParams) -> Result<Value, RpcError> {
    let fields = fields(&params.name, &params.body, params.html.as_deref())?;
    let (id, now) = (params.id, now_ms());
    let saved = state
        .store
        .write(move |tx| {
            let id = match id {
                None => signatures::add(tx, &fields, now)?,
                Some(id) if signatures::update(tx, id, &fields, now)? => id,
                Some(_) => return Ok(None),
            };
            signatures::get(tx, id)
        })
        .await
        .map_err(crate::session::internal)?
        .value
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such signature"))?;
    Ok(json!(view(saved)))
}

pub(crate) async fn remove(state: &State, params: SignatureRef) -> Result<Value, RpcError> {
    let id = params.id;
    let removed = state
        .store
        .write(move |tx| signatures::remove(tx, id))
        .await
        .map_err(|error: StoreError| crate::session::internal(error))?
        .value;
    if !removed {
        return Err(RpcError::new(codes::NOT_FOUND, "no such signature"));
    }
    Ok(json!({ "removed": true }))
}

/// A suggestion, checked: what it changes, as it would be kept.
struct Suggestion {
    action: SignatureAction,
    /// The signature it changes, deletes or gives, as it is now.
    current: Option<Signature>,
    /// What a `save` keeps.
    fields: Option<Fields>,
    /// The addresses that would start with it.
    addresses: Vec<Identity>,
    /// The account it waits in, when one can be told.
    account_id: Option<String>,
}

impl Suggestion {
    /// As the person is told: "New signature “Lumen”, the default for ada@…".
    fn description(&self) -> String {
        let named = |signature: &Option<Signature>| signature.as_ref().map_or(String::new(), |s| s.name.clone());
        let addresses = self
            .addresses
            .iter()
            .map(|identity| identity.email.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let default_for = |what: String| {
            if addresses.is_empty() {
                what
            } else {
                format!("{what}, the default for {addresses}")
            }
        };
        match self.action {
            SignatureAction::Save if self.current.is_none() => default_for(format!(
                "New signature “{}”",
                self.fields.as_ref().map_or("", |fields| fields.name.as_str())
            )),
            SignatureAction::Save => default_for(format!("Change your signature “{}”", named(&self.current))),
            SignatureAction::Remove => format!("Delete your signature “{}”", named(&self.current)),
            SignatureAction::Default if self.current.is_some() => {
                format!("Use “{}” for {addresses}", named(&self.current))
            }
            SignatureAction::Default => format!("No signature for {addresses}"),
        }
    }

    /// As it is kept with the hold, and run once approved: sanitised, the
    /// addresses as the person's own.
    fn params(&self) -> SignatureSuggestParams {
        SignatureSuggestParams {
            action: self.action,
            id: self.current.as_ref().map(|signature| signature.id),
            name: self.fields.as_ref().map(|fields| fields.name.clone()),
            body: self.fields.as_ref().map(|fields| fields.body.clone()),
            html: self.fields.as_ref().and_then(|fields| fields.html.clone()),
            default_for: self.addresses.iter().map(|identity| identity.email.clone()).collect(),
            // Where its addresses are found again: their account, when they share one.
            account_id: match self.addresses.split_first() {
                Some((first, rest)) if rest.iter().all(|identity| identity.account_id == first.account_id) => {
                    Some(first.account_id.clone())
                }
                _ => None,
            },
        }
    }
}

/// Check a suggestion: for an agent, within the accounts in `scope`, where
/// a signature no address of theirs uses is not there for it.
async fn checked(
    state: &State,
    params: &SignatureSuggestParams,
    scope: Option<Vec<String>>,
) -> Result<Suggestion, RpcError> {
    let invalid = |message: &str| Err(RpcError::new(codes::INVALID_PARAMS, message));
    let mut addresses: Vec<Identity> = Vec::new();
    for address in &params.default_for {
        let identity = crate::identities::resolve(state, address, params.account_id.clone(), scope.clone()).await?;
        if !addresses.iter().any(|known| known.id == identity.id) {
            addresses.push(identity);
        }
    }
    // The signature named, and an account open to the agent whose addresses use it.
    let (current, used_in) = match params.id {
        None => (None, None),
        Some(id) => {
            let open = scope.clone();
            let found = state
                .store
                .read(move |conn| {
                    let Some(signature) = signatures::get(conn, id)? else {
                        return Ok(None);
                    };
                    let accounts = match open {
                        Some(open) => open,
                        None => return Ok(Some((signature, None))),
                    };
                    for account in accounts {
                        if identities::list(conn, &account)?
                            .iter()
                            .any(|identity| identity.signature_id == Some(id))
                        {
                            return Ok(Some((signature, Some(account))));
                        }
                    }
                    // In use by none of its addresses: not there for an agent.
                    Ok(None)
                })
                .await
                .map_err(crate::session::internal)?
                .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such signature"))?;
            (Some(found.0), found.1)
        }
    };
    let fields = match params.action {
        SignatureAction::Save => {
            let name = params
                .name
                .clone()
                .or_else(|| current.as_ref().map(|signature| signature.name.clone()))
                .unwrap_or_default();
            // A change that gives no text keeps the signature's own.
            let given = params.body.is_some() || params.html.is_some();
            let (body, html) = match &current {
                Some(signature) if !given => (signature.body.clone(), signature.html.clone()),
                _ => (params.body.clone().unwrap_or_default(), params.html.clone()),
            };
            Some(fields(&name, &body, html.as_deref())?)
        }
        SignatureAction::Remove if current.is_none() => return invalid("say which signature to delete (id)"),
        SignatureAction::Default if addresses.is_empty() => {
            return invalid("say which addresses start with it (default_for)");
        }
        SignatureAction::Remove | SignatureAction::Default => None,
    };
    if params.action == SignatureAction::Remove && !addresses.is_empty() {
        return invalid("a deleted signature is nobody's default: leave out default_for");
    }
    let account_id = addresses
        .first()
        .map(|identity| identity.account_id.clone())
        .or(used_in)
        .or_else(|| params.account_id.clone())
        .or_else(|| scope.and_then(|open| (open.len() == 1).then(|| open[0].clone())));
    Ok(Suggestion {
        action: params.action,
        current,
        fields,
        addresses,
        account_id,
    })
}

/// What an agent's suggestion is about, as the person is told; the request
/// as it waits, checked and sanitised; and every account it touches, the
/// one it waits in last.
pub(crate) async fn held(
    state: &State,
    params: &SignatureSuggestParams,
    scope: Option<Vec<String>>,
) -> Result<(About, Value, Vec<String>), RpcError> {
    let suggestion = checked(state, params, scope).await?;
    let Some(account_id) = suggestion.account_id.clone() else {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "say which account it is for: default_for or account_id",
        ));
    };
    let mut touched: Vec<String> = Vec::new();
    for account in suggestion.addresses.iter().map(|identity| &identity.account_id) {
        if *account != account_id && !touched.contains(account) {
            touched.push(account.clone());
        }
    }
    touched.push(account_id.clone());
    let description = suggestion.description();
    let about = About {
        account_id,
        reason: Reason::Signature,
        subject: description.clone(),
        description,
        draft: None,
        change: None,
        send: None,
        people: Vec::new(),
    };
    Ok((about, json!(suggestion.params()), touched))
}

/// The request as the person edited it before approving: its name, text and
/// addresses theirs, its action and signature the agent's.
fn edited(params: SignatureSuggestParams, edit: Option<SignatureSuggestParams>) -> SignatureSuggestParams {
    match edit {
        None => params,
        Some(edit) => SignatureSuggestParams {
            name: edit.name.or(params.name),
            body: edit.body.or(params.body),
            html: edit.html.or(params.html),
            // The addresses the person ticked, in any account.
            default_for: edit.default_for,
            account_id: edit.account_id,
            ..params
        },
    }
}

/// Check an edit before a hold is decided on it.
pub(crate) async fn check_edit(
    state: &State,
    params: SignatureSuggestParams,
    edit: SignatureSuggestParams,
) -> Result<(), RpcError> {
    checked(state, &edited(params, Some(edit)), None).await.map(|_| ())
}

/// A suggestion approved, as the person edited it (`edit`) or as made: the
/// signature written, changed or deleted, and the addresses given it.
pub(crate) async fn apply(
    state: &State,
    params: SignatureSuggestParams,
    edit: Option<SignatureSuggestParams>,
) -> Result<Value, RpcError> {
    let suggestion = checked(state, &edited(params, edit), None).await?;
    let now = now_ms();
    let Suggestion {
        action,
        current,
        fields,
        addresses,
        ..
    } = suggestion;
    let given: Vec<String> = addresses.iter().map(|identity| identity.email.clone()).collect();
    let done = state
        .store
        .write(move |tx| {
            let id = current.as_ref().map(|signature| signature.id);
            let target = match (action, fields) {
                (SignatureAction::Save, Some(fields)) => match id {
                    None => Some(signatures::add(tx, &fields, now)?),
                    Some(id) if signatures::update(tx, id, &fields, now)? => Some(id),
                    Some(_) => return Ok(None),
                },
                (SignatureAction::Remove, _) => {
                    if !signatures::remove(tx, id.unwrap_or_default())? {
                        return Ok(None);
                    }
                    None
                }
                _ => id,
            };
            for identity in &addresses {
                identities::set_signature(tx, identity.id, target)?;
            }
            match target {
                Some(id) => Ok(Some(signatures::get(tx, id)?)),
                None => Ok(Some(None)),
            }
        })
        .await
        .map_err(|error| match error {
            StoreError::Conflict(message) => RpcError::new(codes::CONFLICT, message),
            other => crate::session::internal(other),
        })?
        .value
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such signature"))?;
    Ok(json!({
        "signature": done.map(view),
        "removed": action == SignatureAction::Remove,
        "default_for": given,
    }))
}

fn view(signature: Signature) -> SignatureView {
    SignatureView {
        id: signature.id,
        name: signature.name,
        body: signature.body,
        html: signature.html,
        updated_at: signature.updated_at,
    }
}
