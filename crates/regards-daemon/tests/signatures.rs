//! Signatures (ADR-0021) end to end: a list for every account, one default
//! per address that new drafts get (a formatted one whole, its pictures the
//! draft's own), and the signature text the address editor still sends
//! becoming one of the list. Only the app manages them: an agent reads those
//! its addresses use, and its suggestions wait.

#[path = "../../regards-imap/tests/support/fake_imap.rs"]
mod fake_imap;
#[path = "../../regards-smtp/tests/support/fake_smtp.rs"]
mod fake_smtp;
#[path = "support/world.rs"]
mod world;

use mail_parser::{MessageParser, MimeHeaders};
use regards_core::encoding::base64;
use regards_core::headers::Person;
use regards_daemon::DEFAULT_LATE_SEND_GRACE;
use regards_ipc::protocol::{
    AccountRef, AgentAccess, AgentAccessParams, ClientKind, DraftCreateParams, DraftImagesResult, DraftRef,
    DraftSendParams, DraftUpdateParams, DraftView, HoldApproveParams, HoldListParams, HoldListResult, HoldReason,
    HoldStatus, HoldView, IdentityListResult, IdentitySaveParams, IdentitySetSignatureParams, IdentityView, RpcError,
    SignatureAction, SignatureAddress, SignatureListResult, SignatureRef, SignatureSaveParams, SignatureSuggestParams,
    SignatureView, codes, methods,
};
use regards_ipc::{Client, ClientError};
use serde_json::Value;
use world::{Running, World};

async fn own_identity(desktop: &mut Client, account_id: &str) -> IdentityView {
    let listed: IdentityListResult = desktop
        .call(
            methods::IDENTITY_LIST,
            AccountRef {
                account_id: account_id.into(),
            },
        )
        .await
        .unwrap();
    listed.identities.into_iter().next().unwrap()
}

fn refusal<T: std::fmt::Debug>(result: Result<T, ClientError>) -> RpcError {
    match result {
        Err(ClientError::Rpc(error)) => error,
        other => panic!("expected an RPC error, got {other:?}"),
    }
}

/// The id of the hold a refused request was held as.
fn held<T: std::fmt::Debug>(result: Result<T, ClientError>) -> i64 {
    let error = refusal(result);
    assert_eq!(error.code, codes::HELD, "{}", error.message);
    error.data.unwrap()["hold_id"].as_i64().unwrap()
}

async fn set_access(desktop: &mut Client, account_id: &str, access: AgentAccess) {
    let _: Value = desktop
        .call(
            methods::ACCOUNT_SET_AGENT_ACCESS,
            AgentAccessParams {
                account_id: account_id.into(),
                access,
            },
        )
        .await
        .unwrap();
}

async fn hold(desktop: &mut Client, id: i64) -> HoldView {
    let listed: HoldListResult = desktop
        .call(
            methods::HOLD_LIST,
            HoldListParams {
                pending: false,
                limit: None,
            },
        )
        .await
        .unwrap();
    listed.holds.into_iter().find(|hold| hold.id == id).unwrap()
}

async fn approve(desktop: &mut Client, id: i64, signature: Option<SignatureSuggestParams>) -> HoldView {
    let approved: HoldView = desktop
        .call(
            methods::HOLD_APPROVE,
            HoldApproveParams {
                id,
                text: None,
                signature,
            },
        )
        .await
        .unwrap();
    assert_eq!(approved.status, HoldStatus::Approved, "{:?}", approved.error);
    approved
}

fn suggest(action: SignatureAction) -> SignatureSuggestParams {
    SignatureSuggestParams {
        action,
        id: None,
        name: None,
        body: None,
        html: None,
        default_for: Vec::new(),
        account_id: None,
    }
}

async fn signatures(desktop: &mut Client) -> Vec<(String, String)> {
    let listed: SignatureListResult = desktop.call(methods::SIGNATURE_LIST, Value::Null).await.unwrap();
    listed.signatures.into_iter().map(|s| (s.name, s.body)).collect()
}

async fn new_draft(desktop: &mut Client, account_id: &str) -> DraftView {
    desktop
        .call(
            methods::DRAFT_CREATE,
            DraftCreateParams {
                account_id: account_id.into(),
                to: vec![Person {
                    name: None,
                    address: Some("bob@example.test".into()),
                }],
                subject: "Plans".into(),
                body: "Hello".into(),
                ..DraftCreateParams::default()
            },
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn editing_an_addresss_signature_text_edits_it_instead_of_adding_copies() {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        mut desktop, handle, ..
    } = world.start().await;
    let account = world.add_account(&mut desktop).await;
    let own = own_identity(&mut desktop, &account.id).await;
    let save = |id: Option<i64>, email: &str, signature: &str| IdentitySaveParams {
        id,
        account_id: account.id.clone(),
        name: own.name.clone(),
        email: email.into(),
        signature_id: None,
        signature: signature.into(),
    };

    // Typed letter by letter in the address editor: one signature, its text the last.
    let mut kept = None;
    for text in ["A", "Ad", "Ada L."] {
        let saved: IdentityView = desktop
            .call(methods::IDENTITY_SAVE, save(Some(own.id), &own.email, text))
            .await
            .unwrap();
        assert!(
            kept.is_none() || kept == saved.signature_id,
            "a new signature for {text:?}"
        );
        kept = saved.signature_id;
    }
    assert_eq!(
        signatures(&mut desktop).await,
        [(own.email.clone(), "Ada L.".to_owned())]
    );

    // Shared with another address, it stays as it is for that one.
    let alias: IdentityView = desktop
        .call(methods::IDENTITY_SAVE, save(None, "ada@alias.test", "Ada L."))
        .await
        .unwrap();
    assert_eq!(alias.signature_id, kept);
    let changed: IdentityView = desktop
        .call(methods::IDENTITY_SAVE, save(Some(own.id), &own.email, "Ada Lovelace"))
        .await
        .unwrap();
    assert_ne!(changed.signature_id, kept);
    let alias_now = desktop
        .call::<_, IdentityListResult>(
            methods::IDENTITY_LIST,
            AccountRef {
                account_id: account.id.clone(),
            },
        )
        .await
        .unwrap()
        .identities
        .into_iter()
        .find(|identity| identity.id == alias.id)
        .unwrap();
    assert_eq!(alias_now.signature.as_str(), "Ada L.");
    assert_eq!(signatures(&mut desktop).await.len(), 2);
    handle.abort();
}

#[tokio::test]
async fn an_address_uses_one_of_the_list_and_new_drafts_get_it() {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    let account = world.add_account(&mut desktop).await;
    let save = |id: Option<i64>, name: &str, body: &str| SignatureSaveParams {
        id,
        name: name.into(),
        body: body.into(),
        html: None,
    };

    // Kept by name; a name and some text are needed.
    let formal: SignatureView = desktop
        .call(
            methods::SIGNATURE_SAVE,
            save(None, " Formal ", "Ada Lovelace\nEngines Ltd\n\n"),
        )
        .await
        .unwrap();
    assert_eq!(
        (formal.name.as_str(), formal.body.as_str()),
        ("Formal", "Ada Lovelace\nEngines Ltd")
    );
    let short: SignatureView = desktop
        .call(methods::SIGNATURE_SAVE, save(None, "Short", "Ada"))
        .await
        .unwrap();
    assert_eq!(
        signatures(&mut desktop).await,
        [
            ("Formal".to_owned(), "Ada Lovelace\nEngines Ltd".to_owned()),
            ("Short".to_owned(), "Ada".to_owned()),
        ]
    );
    for empty in [save(None, "", "Ada"), save(None, "Blank", "  ")] {
        let refused = desktop.call::<_, SignatureView>(methods::SIGNATURE_SAVE, empty).await;
        assert!(matches!(refused, Err(ClientError::Rpc(e)) if e.code == codes::INVALID_PARAMS));
    }

    // The address's default: new drafts get it.
    let own = own_identity(&mut desktop, &account.id).await;
    let chosen: IdentityView = desktop
        .call(
            methods::IDENTITY_SET_SIGNATURE,
            IdentitySetSignatureParams {
                id: own.id,
                signature_id: Some(formal.id),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (chosen.signature_id, chosen.signature.as_str()),
        (Some(formal.id), "Ada Lovelace\nEngines Ltd")
    );
    let draft = new_draft(&mut desktop, &account.id).await;
    assert_eq!(draft.body, "Hello\n\nAda Lovelace\nEngines Ltd");

    // The address editor still sends text: the signature with that text is used, not a copy.
    let saved: IdentityView = desktop
        .call(
            methods::IDENTITY_SAVE,
            IdentitySaveParams {
                id: Some(own.id),
                account_id: account.id.clone(),
                name: own.name.clone(),
                email: own.email.clone(),
                signature_id: None,
                signature: "Ada".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.signature_id, Some(short.id));
    assert_eq!(signatures(&mut desktop).await.len(), 2);

    // Deleted from the list: the address has none.
    let _: Value = desktop
        .call(methods::SIGNATURE_REMOVE, SignatureRef { id: short.id })
        .await
        .unwrap();
    let own = own_identity(&mut desktop, &account.id).await;
    assert_eq!((own.signature_id, own.signature.as_str()), (None, ""));
    assert_eq!(new_draft(&mut desktop, &account.id).await.body, "Hello");

    // With formatting and a picture: kept sanitised, its text made from it.
    let formatted: SignatureView = desktop
        .call(
            methods::SIGNATURE_SAVE,
            SignatureSaveParams {
                html: Some(
                    "<p><strong>Ada</strong> <span style=\"color: #1565c0\">Engines Ltd</span></p>\
                     <p><img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"\"></p>\
                     <img src=\"https://tracker.test/p.gif\"><script>x()</script>"
                        .into(),
                ),
                ..save(None, "Logo", "Ada Engines Ltd")
            },
        )
        .await
        .unwrap();
    let html = formatted.html.unwrap();
    assert!(
        html.contains("<strong>Ada</strong>") && html.contains("data:image/png;base64,iVBORw0KGgo="),
        "{html}"
    );
    assert!(!html.contains("tracker") && !html.contains("script"), "{html}");
    assert_eq!(formatted.body, "Ada Engines Ltd", "its text, as the editor gives it");

    // Agents never manage them; with no account open to them, they see none.
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();
    let listed: SignatureListResult = agent.call(methods::SIGNATURE_LIST, Value::Null).await.unwrap();
    assert!(listed.signatures.is_empty() && listed.addresses.is_empty());
    let refused = agent
        .call::<_, SignatureView>(methods::SIGNATURE_SAVE, save(None, "Mine", "Agent"))
        .await;
    assert_eq!(refusal(refused).code, codes::FORBIDDEN);
    let refused = agent
        .call::<_, Value>(methods::SIGNATURE_REMOVE, SignatureRef { id: formal.id })
        .await;
    assert_eq!(refusal(refused).code, codes::FORBIDDEN);
    handle.abort();
}

async fn get_draft(desktop: &mut Client, id: i64) -> DraftView {
    desktop.call(methods::DRAFT_GET, DraftRef { id }).await.unwrap()
}

const LOGO: &[u8] = b"\x89PNG\r\n\x1a\n a round logo";

#[tokio::test]
async fn a_formatted_signature_goes_into_new_drafts_whole_and_stays_through_an_agents_edit() {
    let mut world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    let account = world.add_account(&mut desktop).await;
    let card: SignatureView = desktop
        .call(
            methods::SIGNATURE_SAVE,
            SignatureSaveParams {
                id: None,
                name: "Card".into(),
                body: "Ada Lovelace\nEngines Ltd".into(),
                html: Some(format!(
                    "<table border=\"0\"><tr><td><img src=\"data:image/png;base64,{}\" alt=\"Logo\" width=\"48\"></td>\
                     <td><p><strong>Ada Lovelace</strong><br>Engines Ltd</p></td></tr></table>",
                    base64(LOGO)
                )),
            },
        )
        .await
        .unwrap();
    let own = own_identity(&mut desktop, &account.id).await;
    let _: IdentityView = desktop
        .call(
            methods::IDENTITY_SET_SIGNATURE,
            IdentitySetSignatureParams {
                id: own.id,
                signature_id: Some(card.id),
            },
        )
        .await
        .unwrap();
    set_access(&mut desktop, &account.id, AgentAccess::Triage).await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();

    // Whoever starts it, the person or an agent: the signature's text in the
    // plain version, the signature itself in the formatted one, its picture
    // one of the draft's own. It used to be the text alone.
    let mine = new_draft(&mut desktop, &account.id).await.id;
    let agents = new_draft(&mut agent, &account.id).await.id;
    for id in [mine, agents] {
        let draft = get_draft(&mut desktop, id).await;
        assert_eq!(draft.body, "Hello\n\nAda Lovelace\nEngines Ltd");
        let html = draft.html.expect("formatted");
        let [picture] = draft.attachments.as_slice() else {
            panic!("one picture: {:?}", draft.attachments)
        };
        let cid = picture.content_id.as_deref().expect("an image of the text");
        assert_eq!(picture.name, "signature-1.png");
        assert!(html.starts_with("<p>Hello</p><table border=\"0\">"), "{html}");
        assert!(
            html.contains(&format!("<img src=\"cid:{cid}\" alt=\"Logo\" width=\"48\">")),
            "{html}"
        );
        assert!(
            html.contains("<strong>Ada Lovelace</strong>") && !html.contains("data:"),
            "{html}"
        );
        assert_eq!(html.matches("Ada Lovelace").count(), 1, "once: {html}");
        let shown: DraftImagesResult = desktop.call(methods::DRAFT_IMAGES, DraftRef { id }).await.unwrap();
        assert_eq!(shown.images[0].data, base64(LOGO));
    }

    // An agent's edit gives the whole text, plain: the signature it keeps
    // stays formatted, with the same picture.
    let before = get_draft(&mut desktop, agents).await;
    let edit = |id: i64, body: &str| DraftUpdateParams {
        id,
        to: before.to.clone(),
        cc: vec![],
        bcc: vec![],
        subject: "Plans".into(),
        body: body.into(),
        html: None,
    };
    let _: DraftView = agent
        .call(
            methods::DRAFT_UPDATE,
            edit(agents, "Hello Bob,\n\nSee you on Friday.\n\nAda Lovelace\nEngines Ltd"),
        )
        .await
        .unwrap();
    let edited = get_draft(&mut desktop, agents).await;
    let html = edited.html.expect("still formatted");
    assert!(
        html.starts_with("<p>Hello Bob,</p><p>See you on Friday.</p><table border=\"0\">"),
        "{html}"
    );
    assert_eq!(edited.attachments.len(), 1, "the same picture, not another");
    let cid = edited.attachments[0].content_id.clone().unwrap();
    assert_eq!(Some(&cid), before.attachments[0].content_id.as_ref());
    assert!(html.contains(&format!("cid:{cid}")), "{html}");

    // Sent as it is: the picture goes with the HTML, the text with the plain part.
    let _: Value = desktop
        .call(
            methods::DRAFT_SEND,
            DraftSendParams {
                id: agents,
                undo_seconds: Some(0),
                send_at: None,
                remind_at: None,
            },
        )
        .await
        .unwrap();
    let sent = world.next_message().await;
    let parsed = MessageParser::new().parse(&sent).unwrap();
    let sent_html = parsed.body_html(0).unwrap();
    assert!(
        sent_html.contains(&format!("cid:{cid}")) && sent_html.contains("<strong>Ada Lovelace</strong>"),
        "{sent_html}"
    );
    let part = parsed
        .parts
        .iter()
        .find(|part| part.content_id() == Some(cid.as_str()))
        .expect("the picture went with the message");
    assert_eq!(part.contents(), LOGO);
    let text = parsed.body_text(0).unwrap();
    assert!(text.contains("Ada Lovelace") && text.contains("Engines Ltd"), "{text}");

    // Its signature taken out, or edited: plain text, as written.
    for body in ["Hello\n\nAda", "Hello\n\nAda Lovelace\nEngines Ltd, Paris"] {
        let _: DraftView = agent.call(methods::DRAFT_UPDATE, edit(mine, body)).await.unwrap();
        let plain = get_draft(&mut desktop, mine).await;
        assert_eq!((plain.body.as_str(), plain.html), (body, None));
    }
    handle.abort();
}

#[tokio::test]
async fn an_agent_reads_only_the_signatures_its_addresses_use() {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    let work = world.add_account(&mut desktop).await;
    let home = world.add_account_as(&mut desktop, "Ada", "ada@home.test").await;
    let save = |name: &str, body: &str| SignatureSaveParams {
        id: None,
        name: name.into(),
        body: body.into(),
        html: None,
    };
    let studio: SignatureView = desktop
        .call(methods::SIGNATURE_SAVE, save("Studio", "Ada, Engines Ltd"))
        .await
        .unwrap();
    let family: SignatureView = desktop
        .call(methods::SIGNATURE_SAVE, save("Family", "Ada x"))
        .await
        .unwrap();
    let _unused: SignatureView = desktop
        .call(methods::SIGNATURE_SAVE, save("Draft idea", "Ada?"))
        .await
        .unwrap();
    for (account, signature) in [(&work.id, studio.id), (&home.id, family.id)] {
        let own = own_identity(&mut desktop, account).await;
        let _: IdentityView = desktop
            .call(
                methods::IDENTITY_SET_SIGNATURE,
                IdentitySetSignatureParams {
                    id: own.id,
                    signature_id: Some(signature),
                },
            )
            .await
            .unwrap();
    }
    set_access(&mut desktop, &work.id, AgentAccess::Read).await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();
    let listed: SignatureListResult = agent.call(methods::SIGNATURE_LIST, Value::Null).await.unwrap();
    assert_eq!(
        listed.signatures.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Studio"],
        "not the closed account's, nor one no address uses"
    );
    assert_eq!(
        listed.addresses,
        [SignatureAddress {
            account_id: work.id.clone(),
            address: "ada@example.test".into(),
            signature_id: Some(studio.id),
        }]
    );

    // Reading is not suggesting: that needs triage.
    let refused = agent
        .call::<_, Value>(
            methods::SIGNATURE_SUGGEST,
            SignatureSuggestParams {
                name: Some("Short".into()),
                body: Some("Ada".into()),
                default_for: vec!["ada@example.test".into()],
                ..suggest(SignatureAction::Save)
            },
        )
        .await;
    assert_eq!(refusal(refused).code, codes::FORBIDDEN);

    // Nor does a signature it cannot see, or an address it cannot use, become one it can.
    set_access(&mut desktop, &work.id, AgentAccess::Triage).await;
    let hidden = agent
        .call::<_, Value>(
            methods::SIGNATURE_SUGGEST,
            SignatureSuggestParams {
                id: Some(family.id),
                name: Some("Family".into()),
                body: Some("Changed".into()),
                ..suggest(SignatureAction::Save)
            },
        )
        .await;
    assert_eq!(refusal(hidden).code, codes::NOT_FOUND);
    let elsewhere = agent
        .call::<_, Value>(
            methods::SIGNATURE_SUGGEST,
            SignatureSuggestParams {
                id: Some(studio.id),
                default_for: vec!["ada@home.test".into()],
                ..suggest(SignatureAction::Default)
            },
        )
        .await;
    assert_eq!(refusal(elsewhere).code, codes::NOT_FOUND);
    let closed = agent
        .call::<_, Value>(
            methods::SIGNATURE_SUGGEST,
            SignatureSuggestParams {
                id: Some(studio.id),
                default_for: vec!["ada@home.test".into()],
                account_id: Some(home.id.clone()),
                ..suggest(SignatureAction::Default)
            },
        )
        .await;
    assert_eq!(refusal(closed).code, codes::FORBIDDEN);
    handle.abort();
}

#[tokio::test]
async fn an_agents_signature_waits_for_the_person_who_may_change_it_first() {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    let account = world.add_account(&mut desktop).await;
    set_access(&mut desktop, &account.id, AgentAccess::Triage).await;
    let mut agent = Client::connect(&endpoint, ClientKind::Mcp).await.unwrap();

    // A new one, for the person's address: it waits, sanitised.
    let asked = SignatureSuggestParams {
        name: Some(" Lumen ".into()),
        // Text is best given too: made from the HTML, spaces after bold words are lost.
        body: Some("Ada · Lumen Access".into()),
        html: Some(
            "<p><strong>Ada</strong> · Lumen Access</p>\
             <img src=\"https://tracker.test/p.gif\"><script>x()</script>"
                .into(),
        ),
        default_for: vec!["ada@example.test".into()],
        ..suggest(SignatureAction::Save)
    };
    let id = held(agent.call::<_, Value>(methods::SIGNATURE_SUGGEST, asked).await);
    let waiting = hold(&mut desktop, id).await;
    assert_eq!(
        (
            waiting.reason,
            waiting.description.as_str(),
            waiting.account_id.as_str()
        ),
        (
            HoldReason::Signature,
            "New signature “Lumen”, the default for ada@example.test",
            account.id.as_str()
        )
    );
    let kept = waiting.params["html"].as_str().unwrap();
    assert!(kept.contains("<strong>Ada</strong>"), "{kept}");
    assert!(!kept.contains("tracker") && !kept.contains("script"), "{kept}");
    assert_eq!(waiting.params["body"], "Ada · Lumen Access");
    assert!(
        signatures(&mut desktop).await.is_empty(),
        "nothing until it is approved"
    );
    let own = own_identity(&mut desktop, &account.id).await;
    assert_eq!(own.signature_id, None);

    // Only a suggested voice takes text; a signature's edit must hold together.
    let as_text = desktop
        .call::<_, HoldView>(
            methods::HOLD_APPROVE,
            HoldApproveParams {
                id,
                text: Some("Ada".into()),
                signature: None,
            },
        )
        .await;
    assert_eq!(refusal(as_text).code, codes::INVALID_PARAMS);
    let unnamed = desktop
        .call::<_, HoldView>(
            methods::HOLD_APPROVE,
            HoldApproveParams {
                id,
                text: None,
                signature: Some(SignatureSuggestParams {
                    name: Some("  ".into()),
                    ..suggest(SignatureAction::Save)
                }),
            },
        )
        .await;
    assert_eq!(refusal(unnamed).code, codes::INVALID_PARAMS);
    assert_eq!(hold(&mut desktop, id).await.status, HoldStatus::Pending);

    // Approved as the person renamed it: kept, and new drafts get it.
    let approved = approve(
        &mut desktop,
        id,
        Some(SignatureSuggestParams {
            name: Some("Lumen Access".into()),
            default_for: vec!["ada@example.test".into()],
            ..suggest(SignatureAction::Save)
        }),
    )
    .await;
    let result = approved.result.unwrap();
    assert_eq!(result["signature"]["name"], "Lumen Access");
    let lumen = result["signature"]["id"].as_i64().unwrap();
    assert_eq!(own_identity(&mut desktop, &account.id).await.signature_id, Some(lumen));
    assert_eq!(
        new_draft(&mut desktop, &account.id).await.body,
        "Hello\n\nAda · Lumen Access"
    );

    // Given to nobody, it waits in the one account open to the agent.
    let spare = held(
        agent
            .call::<_, Value>(
                methods::SIGNATURE_SUGGEST,
                SignatureSuggestParams {
                    name: Some("Short".into()),
                    body: Some("Ada".into()),
                    ..suggest(SignatureAction::Save)
                },
            )
            .await,
    );
    let waiting = hold(&mut desktop, spare).await;
    assert_eq!(
        (waiting.description.as_str(), waiting.account_id.as_str()),
        ("New signature “Short”", account.id.as_str())
    );

    // A default needs addresses; a deletion none.
    for (wrong, code) in [
        (
            SignatureSuggestParams {
                id: Some(lumen),
                ..suggest(SignatureAction::Default)
            },
            codes::INVALID_PARAMS,
        ),
        (suggest(SignatureAction::Remove), codes::INVALID_PARAMS),
        (
            SignatureSuggestParams {
                id: Some(lumen),
                default_for: vec!["ada@example.test".into()],
                ..suggest(SignatureAction::Remove)
            },
            codes::INVALID_PARAMS,
        ),
    ] {
        assert_eq!(
            refusal(agent.call::<_, Value>(methods::SIGNATURE_SUGGEST, wrong).await).code,
            code
        );
    }

    // HTML nested past what Regards sanitises is refused before any of it
    // is read, at once, and nothing waits.
    let deep = SignatureSuggestParams {
        name: Some("Deep".into()),
        body: Some("Ada".into()),
        html: Some(format!("{}Ada{}", "<div>".repeat(200_000), "</div>".repeat(200_000))),
        ..suggest(SignatureAction::Save)
    };
    let started = std::time::Instant::now();
    let refused = refusal(agent.call::<_, Value>(methods::SIGNATURE_SUGGEST, deep).await);
    assert_eq!(
        (refused.code, refused.message.as_str()),
        (codes::INVALID_PARAMS, "that signature's formatting is too complex")
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    // No signature for the address, then the signature deleted: each waits.
    let none = held(
        agent
            .call::<_, Value>(
                methods::SIGNATURE_SUGGEST,
                SignatureSuggestParams {
                    default_for: vec!["ada@example.test".into()],
                    ..suggest(SignatureAction::Default)
                },
            )
            .await,
    );
    assert_eq!(
        hold(&mut desktop, none).await.description,
        "No signature for ada@example.test"
    );
    let delete = held(
        agent
            .call::<_, Value>(
                methods::SIGNATURE_SUGGEST,
                SignatureSuggestParams {
                    id: Some(lumen),
                    ..suggest(SignatureAction::Remove)
                },
            )
            .await,
    );
    assert_eq!(
        hold(&mut desktop, delete).await.description,
        "Delete your signature “Lumen Access”"
    );
    let _ = approve(&mut desktop, delete, None).await;
    assert_eq!(own_identity(&mut desktop, &account.id).await.signature_id, None);
    assert!(signatures(&mut desktop).await.is_empty());
    assert_eq!(new_draft(&mut desktop, &account.id).await.body, "Hello");
    handle.abort();
}
