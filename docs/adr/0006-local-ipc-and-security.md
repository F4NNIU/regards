# ADR-0006: Local IPC transport and security boundary

- **Status:** Accepted
- **Date:** 2026-10-18
- **Deciders:** Project owner

## Context

The daemon (ADR-0005) must be reachable by the desktop app, the CLI and the MCP server, and by nothing else.

- **Spark:** uses a per-user Windows named pipe with JSON-RPC and protocol-version negotiation for its CLI.
- **Alice:** uses loopback TCP with a bearer token kept in a file. That file has no ACL hardening on Windows, and its Tauri bridge passes any `/v1/*` path through from the WebView.

Loopback TCP is reachable by every local user and, through DNS-rebinding mistakes, potentially by web pages.

## Decision

1. **Transport:**
   - **Windows:** a named pipe `\\.\pipe\regards-<hash of user SID>`.
     - Its security descriptor grants access **only to the current user's SID**.
     - It is created with `FILE_FLAG_FIRST_PIPE_INSTANCE` to prevent squatting.
     - The daemon makes no further check of who connects: the security descriptor already lets no other user open the pipe.
     - A client checks the pipe's owner before it sends anything, and connects only to a pipe owned by its own user, Administrators or the system. Another user could otherwise create the name while no daemon runs and pose as the daemon.
     - **Implementation (Phase 0):** the name is `\\.\pipe\regards-<hash of the data directory>` (`DataDirs::scope_id`), not of the user's SID. One daemon serves one data directory, so a development build, the tests and the installed app can run side by side, each with its own. The name is not what keeps other users out. The security descriptor, the first-instance flag and the owner check above do that. The pipe also refuses remote clients.
   - **macOS/Linux:** a Unix domain socket.
     - Location: `$XDG_RUNTIME_DIR/regards/daemon.sock` (Linux) or the per-user Application Support `run/` directory (macOS).
     - The directory is mode `0700` and the socket `0600`.
     - Peer UID is checked with `SO_PEERCRED` / `getpeereid`.
     - **Implementation (Phase 0):** on both systems the socket is `run/daemon.sock` inside the data directory (`DataDirs::runtime`), not in `$XDG_RUNTIME_DIR`. The reason is the same as for the pipe: one daemon per data directory. The modes and the peer check are as above.
   - **No TCP listener in release builds.** A loopback TCP listener exists only behind a `--dev-tcp` flag, for the browser-based UI dev server, and is never enabled in packaged builds.
     - **Implementation:** the `--dev-tcp` flag was never built, and no build of Regards opens a TCP port. Browser-only UI work uses the preview instead (`apps/desktop/preview.html`). The preview is the whole app on made-up mail, with no daemon.
2. **Protocol:**
   - **JSON-RPC 2.0** over length-prefixed frames.
   - The first message is `hello {protocol_versions[], build_id, client_kind}`, and the server answers with the negotiated version.
   - Server-to-client **notifications** carry the change feed (ADR-0007).
   - Errors are **typed** with stable codes. HTTP-style status guessing from text is not used.
   - The schema is generated from Rust types, so the TypeScript and CLI JSON contracts never drift.
3. **Principals.** Every connection is labelled by its principal:
   - `ui`: the desktop bridge only. It holds a per-launch secret passed from the daemon to the desktop process through an inherited handle or stdin, never written to disk when the desktop starts the daemon.
     - **Implementation (Phase 0):**
       - **Handoff:** the daemon generates 256 random bits and prints them once on its stdout pipe, in the same line that signals it is ready. The desktop presents them as `ui_token` in `hello`.
       - **Mismatch:** a wrong token is refused (`FORBIDDEN`), not downgraded to `agent`, so a desktop notices that its daemon was replaced.
       - **Limit:** a same-user process that restarts the daemon itself can obtain a token. That is within the "does not protect against" limit below.
   - `agent`: all CLI and MCP connections, which are subject to per-account access levels (ADR-0012).
   - **Changing access levels, accounts or credentials is allowed only for the `ui` principal.**
     - **Implementation (Phase 1):** `account.add`, `account.remove` and the OAuth sign-in methods (`account.oauth_start`, `account.oauth_finish`, `account.oauth_cancel`, `account.oauth_providers`; ADR-0018) refuse every other principal with `FORBIDDEN`.
     - **Listing accounts:** `account.list` is `ui`-only too, until agent access levels exist (ADR-0012).
4. **Tauri hardening:**
   - The WebView gets a **narrow, explicit command set**: no generic passthrough to the daemon, no shutdown or settings-of-agents from JS without a UI gesture.
   - Minimal Tauri capabilities; strict CSP.
   - The email HTML reader runs in a sandboxed iframe, with its own CSP and remote content blocked until the user opts in. The only script it runs is our own, which reports the message's height (amended 2026-10-22, below).
     - **Implementation (Phase 1), three layers:**
       1. **Sanitising in the daemon (`ammonia`):**
          - **Removed:** scripts, event handlers, forms, frames and objects; links other than `http(s)` and `mailto`; and `data:` anywhere except images.
          - **Inline images:** `cid:` images become `data:` URIs, within a size limit.
          - **Remote images:** removed and counted unless allowed.
          - **Hostile nesting:** sanitising costs grow with the square of the nesting depth. 20,000 nested elements took 0.7 s, and a 1 MB message could take minutes. Above 15,000 start tags (worst case about 0.4 s), the frame shows the message's text with a note instead. (Amended 2026-12-27:) the number of tags alone does not bound the work, so the parser first reads the HTML into nothing, counting what it asks of the tree, and past a fixed amount the text is shown too (`regards-core/src/effort.rs`). The page holds a bounded amount of inline images, however often the text shows them.
       2. **Its own origin:** the desktop serves the result through the `regards-mail` scheme, to the main window only. The response CSP is `default-src 'none'; script-src 'nonce-<new each page>'; style-src 'unsafe-inline'; img-src data:` (plus `https:`/`http:` once remote images are allowed), with `frame-src` limited to the link opener below and `form-action 'none'; base-uri 'none'`.
       3. **The frame:** an `<iframe sandbox="allow-scripts">`: no same-origin access, no forms, no popups and no navigation. The app CSP allows framing only `regards-mail`.
       - **Its height (amended 2026-10-22, the owner's choice):** with an empty sandbox the reader could not know how tall a message is, and the frame filled the screen however short the message. The desktop now adds one script to the page, allowed by a nonce made for that page alone. It only posts the page's height to the reader, which sizes the frame to it (capped at 30,000 px). The message's own scripts are still removed by `ammonia` and, if any survived, refused by the CSP. The script runs in the frame's own origin, which is not the app's, and may fetch nothing (`default-src 'none'`). Without randomness, no script is added and the frame keeps a fixed height.
     - **Links (Phase 1):** web links open in the default browser.
       - **Rewriting:** for the reading frame, the daemon rewrites each `http(s)` link to the desktop's own `regards-mail` opener, `/open?t=<token>&url=<URL>`.
       - **Opening:** the links target a hidden frame inside the message document (`<base target>`; the message's own `<base>`, targets and frames are removed). A click loads the opener there, so the message stays in view. The desktop then checks the token, accepts only `http`/`https` URLs, opens them in the browser and answers 204.
       - **The token:** it is random, new at each launch, and appears only in rewritten links. An image or other resource in a message cannot trigger the opener; only a click on one of its links can.
       - **Logging:** URLs are not logged.
       - **Not yet:** `mailto:` links wait for the composer.
   - **Attaching files (Phase 2):**
     - **Picking:** the system file dialog is opened from Rust (`tauri-plugin-dialog`'s Rust API). The WebView is granted none of the plugin's commands and never sees a path.
     - **Reading:** the bridge hands the chosen paths to the daemon's `draft.attach_file`, which reads each file once into `blobs/` (at most 25 MB per message).
     - **Agents:** that method is `ui` only and must stay so. An agent able to name a path could make the daemon read and send any local file.
5. **Deep links:** a custom URL scheme (`regards://thread/<id>`, `…/draft/<id>`) is registered by the desktop app. Handlers only navigate; they never perform actions.

## Threat model and limits

- **Protects against:** other OS users, remote and web origins, and accidental or prompt-injected misuse by agents, which are limited by access levels, holds and audit.
- **Does not protect against:** malicious software running **as the same user**, which can read the user's files and memory anyway, just as with Spark or any desktop mail client. Documentation says so explicitly, and recommends running coding agents in their own sandboxes, without read access to the app's data directory.

## Alternatives considered

- **Loopback HTTP + bearer token file (Alice).** Simple, but reachable by other local users and DNS-rebinding prone, and the token-file ACL is weak on Windows. Rejected, except as a dev-only option.
- **gRPC over TCP.** Heavier, and has the same exposure. Rejected.
- **No principal separation.** Would let any agent raise its own access level. Rejected.

## Consequences

- Platform-specific transport code (named pipes and Unix sockets) behind one async transport trait. Tokio provides both primitives.
- Browser-only UI development needs the dev TCP flag. CI checks that release builds have it compiled out. *As built:* the preview made the flag unnecessary, so there is nothing to compile out (Decision 1).
- A security review of this boundary is a Phase-5 exit criterion.

## References

- 01 §6, §10 (private research notes); [04 §4](../research/04-alice-compatibility-assessment.md)
