//! Images in a message's text (plan §5.9): kept with a Content-ID, shown
//! back for writing, and sent with the HTML as multipart/related.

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
    ClientKind, DraftAttachImageParams, DraftCreateParams, DraftHtmlParams, DraftImageAttached, DraftImagesResult,
    DraftRef, DraftSendParams, DraftUpdateParams, DraftView, MessageHtml, codes, methods,
};
use regards_ipc::{Client, ClientError};
use serde_json::Value;
use world::{Running, World};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n not really an image, but its bytes";

#[tokio::test]
async fn an_image_in_the_text_is_kept_shown_back_and_sent_with_the_html() {
    let mut world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        mut desktop, handle, ..
    } = world.start().await;
    let account = world.add_account(&mut desktop).await;
    let draft: DraftView = desktop
        .call(
            methods::DRAFT_CREATE,
            DraftCreateParams {
                account_id: account.id.clone(),
                to: vec![Person {
                    name: Some("Bob".into()),
                    address: Some("bob@example.test".into()),
                }],
                subject: "The lake".into(),
                ..DraftCreateParams::default()
            },
        )
        .await
        .unwrap();
    let image = |mime: &str, data: String| DraftAttachImageParams {
        draft_id: draft.id,
        name: "lake.png".into(),
        mime: mime.into(),
        data,
    };

    // Pasted: kept as an image of the text, not a file beside it.
    let pasted: DraftImageAttached = desktop
        .call(methods::DRAFT_ATTACH_IMAGE, image("image/png", base64(PNG)))
        .await
        .unwrap();
    let cid = pasted.content_id.clone();
    assert!(cid.ends_with("@regards"));
    assert_eq!(pasted.draft.attachments[0].content_id.as_deref(), Some(cid.as_str()));

    // Only images, and not too big.
    let refuse = |result: Result<DraftImageAttached, ClientError>| match result {
        Err(ClientError::Rpc(error)) => error.code,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert_eq!(
        refuse(
            desktop
                .call(methods::DRAFT_ATTACH_IMAGE, image("application/pdf", base64(PNG)))
                .await
        ),
        codes::INVALID_PARAMS
    );
    let huge = base64(&vec![0u8; 6 * 1024 * 1024]);
    assert_eq!(
        refuse(
            desktop
                .call(methods::DRAFT_ATTACH_IMAGE, image("image/png", huge))
                .await
        ),
        codes::TOO_LARGE
    );
    assert_eq!(
        refuse(
            desktop
                .call(methods::DRAFT_ATTACH_IMAGE, image("image/png", "not base64!".into()))
                .await
        ),
        codes::INVALID_PARAMS
    );

    // The text refers to it; writing shows it from its bytes.
    let html = format!(r#"<p>Look at this</p><p><img src="cid:{cid}" alt="The lake"></p>"#);
    let _: DraftView = desktop
        .call(
            methods::DRAFT_UPDATE,
            DraftUpdateParams {
                id: draft.id,
                to: draft.to.clone(),
                cc: vec![],
                bcc: vec![],
                subject: "The lake".into(),
                body: String::new(),
                html: Some(html),
            },
        )
        .await
        .unwrap();
    let shown: DraftImagesResult = desktop
        .call(methods::DRAFT_IMAGES, DraftRef { id: draft.id })
        .await
        .unwrap();
    assert_eq!(shown.images.len(), 1, "a save just after pasting keeps it");
    assert_eq!(
        (shown.images[0].content_id.as_str(), shown.images[0].data.as_str()),
        (cid.as_str(), base64(PNG).as_str())
    );

    // Sent: the image goes with the HTML, which refers to it.
    let _: Value = desktop
        .call(
            methods::DRAFT_SEND,
            DraftSendParams {
                id: draft.id,
                undo_seconds: Some(0),
                send_at: None,
                remind_at: None,
            },
        )
        .await
        .unwrap();
    let sent = world.next_message().await;
    let parsed = MessageParser::new().parse(&sent).unwrap();
    assert!(parsed.body_html(0).unwrap().contains(&format!("cid:{cid}")));
    let part = parsed
        .parts
        .iter()
        .find(|part| part.content_id() == Some(cid.as_str()))
        .expect("the image went with the message");
    assert_eq!(part.contents(), PNG);
    let related = parsed
        .parts
        .iter()
        .any(|part| part.content_type().is_some_and(|t| t.subtype() == Some("related")));
    assert!(related, "the HTML and its image together");
    handle.abort();
}

/// The card on which the person approves an agent's send shows the draft as
/// the message it sends, rendered as received mail is (ADR-0023 §11): what
/// the composer cannot hold yet, a code block, shows as it goes; a picture in
/// the text shows from its bytes; links point back at the frame's host.
#[tokio::test]
async fn a_draft_shows_as_the_message_it_sends() {
    let world = World::new(DEFAULT_LATE_SEND_GRACE).await;
    let Running {
        endpoint,
        mut desktop,
        handle,
    } = world.start().await;
    let account = world.add_account(&mut desktop).await;
    let create = |subject: &str| DraftCreateParams {
        account_id: account.id.clone(),
        to: vec![Person {
            name: Some("Bob".into()),
            address: Some("bob@example.test".into()),
        }],
        subject: subject.into(),
        body: "Only text.".into(),
        ..DraftCreateParams::default()
    };
    let draft: DraftView = desktop.call(methods::DRAFT_CREATE, create("The lake")).await.unwrap();
    let pasted: DraftImageAttached = desktop
        .call(
            methods::DRAFT_ATTACH_IMAGE,
            DraftAttachImageParams {
                draft_id: draft.id,
                name: "lake.png".into(),
                mime: "image/png".into(),
                data: base64(PNG),
            },
        )
        .await
        .unwrap();
    let cid = pasted.content_id;
    let html = format!(
        "<p>Run this:</p><pre><code>let x = 1;</code></pre>\
         <p><a href=\"https://example.org/page\">Our site</a></p>\
         <p><img src=\"cid:{cid}\" alt=\"The lake\"></p>"
    );
    let _: DraftView = desktop
        .call(
            methods::DRAFT_UPDATE,
            DraftUpdateParams {
                id: draft.id,
                to: draft.to.clone(),
                cc: vec![],
                bcc: vec![],
                subject: "The lake".into(),
                body: "Run this: let x = 1; Our site".into(),
                html: Some(html),
            },
        )
        .await
        .unwrap();
    let shown = |id: i64, link_prefix: Option<&str>| DraftHtmlParams {
        id,
        link_prefix: link_prefix.map(str::to_owned),
    };

    let page: MessageHtml = desktop
        .call(
            methods::DRAFT_HTML,
            shown(draft.id, Some("regards-mail://localhost/open?t=k&url=")),
        )
        .await
        .unwrap();
    assert!(
        page.html.contains("<pre>") && page.html.contains("let x = 1;"),
        "{}",
        page.html
    );
    assert!(
        page.html.contains(&format!("data:image/png;base64,{}", base64(PNG))),
        "the picture from its bytes: {}",
        page.html
    );
    assert!(page.html.contains("The lake"), "its description");
    assert!(
        page.html.contains("url=https%3A%2F%2Fexample.org%2Fpage"),
        "the link opens through the frame's host: {}",
        page.html
    );
    assert!(
        !page.html.contains("bob@example.test"),
        "the text only, not who it goes to"
    );
    assert_eq!(page.blocked_remote, 0);

    // Nothing to show as formatted: the card shows the text itself.
    let plain: DraftView = desktop.call(methods::DRAFT_CREATE, create("Plain")).await.unwrap();
    let refuse = |result: Result<MessageHtml, ClientError>| match result {
        Err(ClientError::Rpc(error)) => error.code,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert_eq!(
        refuse(desktop.call(methods::DRAFT_HTML, shown(plain.id, None)).await),
        codes::NOT_FOUND
    );
    assert_eq!(
        refuse(desktop.call(methods::DRAFT_HTML, shown(draft.id + 1000, None)).await),
        codes::NOT_FOUND
    );
    let long = "x".repeat(513);
    assert_eq!(
        refuse(desktop.call(methods::DRAFT_HTML, shown(draft.id, Some(&long))).await),
        codes::INVALID_PARAMS
    );
    // For the person's own window: an agent reads its drafts as Markdown.
    let mut agent = Client::connect(&endpoint, ClientKind::Cli).await.unwrap();
    assert_eq!(
        refuse(agent.call(methods::DRAFT_HTML, shown(draft.id, None)).await),
        codes::FORBIDDEN
    );
    handle.abort();
}
