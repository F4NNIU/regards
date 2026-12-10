# Where each slide comes from

Each row names the files a slide was checked against: the code, the decisions in
`docs/adr/`, and the website for measured figures. When one of them changes,
the slide may be out of date. `node docs/course/tools/facts.mjs` lists those
slides, comparing with the commit on the cover.

Slides without a row (the cover, the map, the part openings, the recaps and the
quizzes without one) only repeat what other slides say: read them again when a
slide of their part changes.

| Slide | Files |
| --- | --- |
| `programs` | `README.md`, `docs/adr/0005-process-model.md`, `crates/regards-cli/Cargo.toml`, `apps/desktop/src-tauri/tauri.conf.json` |
| `daemon` | `README.md`, `docs/adr/0005-process-model.md`, `apps/desktop/src-tauri/src/background.rs` |
| `client-server` | `docs/adr/0005-process-model.md`, `README.md` |
| `network` | `docs/adr/0006-local-ipc-and-security.md`, `README.md` |
| `protocols` | `crates/regards-imap/src/lib.rs`, `crates/regards-imap/src/conn.rs`, `docs/adr/0006-local-ipc-and-security.md` |
| `data-basics` | `docs/adr/0008-storage-and-search.md`, `crates/regards-store/src/blobs.rs` |
| `secrets` | `crates/regards-store/src/blobs.rs`, `crates/regards-vault/src/lib.rs`, `docs/adr/0006-local-ipc-and-security.md`, `crates/regards-imap/src/lib.rs`, `crates/regards-smtp/src/lib.rs` |
| `code-basics` | `Cargo.toml`, `crates/regards-imap/Cargo.toml`, `deny.toml`, `CONTRIBUTING.md`, `.github/workflows/ci.yml`, `crates/regards-ispdb/README.md` |
| `letter-analogy` | `docs/adr/0019-send-while-off-in-1-1.md`, `README.md` |
| `journey` | `crates/regards-smtp/src/lib.rs`, `crates/regards-imap/src/lib.rs` |
| `three-protocols` | `crates/regards-smtp/src/lib.rs`, `crates/regards-imap/src/lib.rs`, `crates/regards-daemon/src/discover.rs`, `docs/adr/0016-v1-scope-imap-only.md` |
| `raw-message` | `crates/regards-store/migrations/0003_messages.sql`, `docs/adr/0008-storage-and-search.md`, `crates/regards-daemon/src/prefetch.rs` |
| `mime-tree` | `Cargo.toml`, `crates/regards-core/src/body.rs`, `docs/adr/0006-local-ipc-and-security.md` |
| `message-ids` | `crates/regards-store/migrations/0007_threads.sql`, `crates/regards-store/src/threads.rs` |
| `imap-session` | `crates/regards-imap/src/lib.rs`, `crates/regards-imap/src/messages.rs`, `docs/adr/0009-mail-protocol-stack.md` |
| `mailboxes` | `crates/regards-core/src/mailbox.rs`, `crates/regards-store/migrations/0002_mailboxes.sql`, `crates/regards-imap/src/utf7.rs` |
| `uids` | `crates/regards-daemon/src/sync.rs`, `crates/regards-store/migrations/0003_messages.sql`, `crates/regards-store/migrations/0012_marks.sql` |
| `flags` | `crates/regards-store/migrations/0003_messages.sql`, `crates/regards-imap/src/messages.rs`, `crates/regards-store/migrations/0012_marks.sql` |
| `condstore` | `crates/regards-daemon/src/sync.rs`, `crates/regards-imap/src/messages.rs`, `crates/regards-imap/src/lib.rs`, `docs/adr/0009-mail-protocol-stack.md` |
| `idle` | `crates/regards-daemon/src/push.rs`, `crates/regards-daemon/src/lib.rs`, `crates/regards-imap/src/conn.rs` |
| `imap-extensions` | `crates/regards-imap/src/messages.rs`, `crates/regards-imap/src/lib.rs`, `crates/regards-daemon/src/labels.rs`, `crates/regards-daemon/src/push.rs` |
| `check-1` | `crates/regards-smtp/src/lib.rs`, `crates/regards-imap/src/lib.rs`, `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/push.rs` |
| `local-first` | `crates/regards-daemon/src/prefetch.rs`, `docs/privacy.md` |
| `vs-click` | `website/src/blog/searching-100000-messages.en.html`, `crates/regards-daemon/src/prefetch.rs` |
| `vs-table` | `website/src/blog/searching-100000-messages.en.html`, `docs/agents.md`, `docs/privacy.md`, `README.md` |
| `vs-weight` | `website/src/speed/data.json`, `website/src/speed/words.json`, `bench/results/2026-11-15-0.4.0.json`, `Cargo.toml`, `crates/regards-daemon/src/push.rs` |
| `vs-privacy` | `docs/privacy.md`, `crates/regards-net/tests/egress.rs` |
| `vs-fair` | `website/src/speed/data.json`, `docs/adr/0002-technology-stack.md`, `Cargo.toml` |
| `promises` | `docs/privacy.md`, `docs/adr/0015-privacy-telemetry-and-ai.md`, `docs/adr/0019-send-while-off-in-1-1.md`, `crates/regards-net/tests/egress.rs`, `crates/regards-core/src/oauth.rs`, `README.md` |
| `big-picture` | `docs/adr/0005-process-model.md`, `crates/regards-core/src/paths.rs`, `crates/regards-store/src/lib.rs` |
| `why-daemon` | `docs/adr/0005-process-model.md`, `crates/regards-ipc/src/launcher.rs`, `crates/regards-daemon/src/lib.rs` |
| `stack` | `apps/desktop/package.json`, `apps/desktop/src-tauri/Cargo.toml`, `Cargo.toml`, `deny.toml`, `.github/workflows/ci.yml`, `docs/adr/0002-technology-stack.md` |
| `crates` | `Cargo.toml`, `crates/regards-net/tests/egress.rs`, `crates/regards-daemon/src/discover.rs` |
| `ipc` | `crates/regards-ipc/src/endpoint.rs`, `crates/regards-ipc/src/transport/`, `crates/regards-core/src/paths.rs`, `docs/adr/0006-local-ipc-and-security.md` |
| `jsonrpc` | `crates/regards-ipc/src/framing.rs`, `crates/regards-ipc/src/protocol.rs` |
| `principals` | `crates/regards-ipc/src/token.rs`, `crates/regards-ipc/src/launcher.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-cli/src/main.rs` |
| `change-feed` | `crates/regards-daemon/src/feed.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-store/src/lib.rs`, `docs/adr/0007-state-model-intents-undo.md` |
| `app-window` | `apps/desktop/src-tauri/src/background.rs`, `apps/desktop/src-tauri/src/main.rs`, `apps/desktop/src/preview/stops.ts` |
| `data-dir` | `crates/regards-core/src/paths.rs`, `crates/regards-store/src/blobs.rs`, `crates/regards-store/src/search.rs`, `crates/regards-daemon/src/lib.rs`, `apps/desktop/src-tauri/src/background.rs`, `docs/privacy.md`, `apps/desktop/src/SettingsPages.tsx` |
| `sqlite` | `crates/regards-store/src/lib.rs`, `docs/adr/0008-storage-and-search.md` |
| `schema` | `crates/regards-store/migrations/`, `crates/regards-daemon/src/actions.rs` |
| `migrations` | `crates/regards-store/src/migrate.rs`, `crates/regards-store/migrations/`, `docs/adr/0008-storage-and-search.md` |
| `vault` | `crates/regards-vault/src/lib.rs`, `crates/regards-core/src/secret.rs`, `crates/regards-daemon/src/assistant.rs`, `crates/regards-daemon/src/oauth.rs`, `crates/regards-daemon/src/sync.rs`, `docs/privacy.md` |
| `sync-steps` | `crates/regards-daemon/src/sync.rs`, `crates/regards-store/src/mailboxes.rs` |
| `sync-plan` | `crates/regards-daemon/src/sync.rs`, `crates/regards-imap/src/messages.rs`, `crates/regards-store/src/marks.rs` |
| `backfill` | `crates/regards-daemon/src/backfill.rs`, `crates/regards-daemon/src/lib.rs`, `crates/regards-daemon/src/accounts.rs` |
| `push-loop` | `crates/regards-daemon/src/push.rs`, `crates/regards-daemon/src/lib.rs` |
| `engine-rules` | `docs/adr/0009-mail-protocol-stack.md`, `crates/regards-daemon/src/sync.rs`, `crates/regards-imap/src/messages.rs`, `crates/regards-imap/src/conn.rs` |
| `threading` | `crates/regards-store/src/threads.rs`, `crates/regards-store/src/messages.rs`, `crates/regards-daemon/src/mail.rs`, `docs/adr/0009-mail-protocol-stack.md` |
| `check-2` | `docs/adr/0005-process-model.md`, `crates/regards-ipc/src/protocol.rs`, `crates/regards-store/src/accounts.rs`, `crates/regards-daemon/src/sync.rs` |
| `optimistic` | `crates/regards-daemon/src/actions.rs`, `crates/regards-daemon/src/queue.rs`, `crates/regards-store/src/messages.rs`, `apps/desktop/src/actions.ts` |
| `op-queue` | `crates/regards-daemon/src/queue.rs`, `crates/regards-store/src/operations.rs`, `crates/regards-store/migrations/0005_operations.sql`, `crates/regards-store/migrations/0006_moves_and_undo.sql` |
| `moves-undo` | `crates/regards-imap/src/messages.rs`, `crates/regards-daemon/src/actions.rs`, `apps/desktop/src/UndoToast.tsx`, `apps/desktop/src/actions.ts` |
| `compose-mime` | `crates/regards-core/src/compose.rs`, `crates/regards-daemon/src/compose.rs`, `crates/regards-daemon/src/draft_sync.rs`, `crates/regards-store/src/drafts.rs`, `crates/regards-store/src/outbox.rs` |
| `outbox` | `crates/regards-store/src/outbox.rs`, `crates/regards-daemon/src/sender.rs`, `crates/regards-daemon/src/compose.rs`, `apps/desktop/src/SettingsPages.tsx` |
| `at-most-once` | `crates/regards-smtp/src/lib.rs`, `crates/regards-daemon/src/sender.rs`, `crates/regards-store/src/outbox.rs`, `docs/adr/0009-mail-protocol-stack.md` |
| `scheduler` | `crates/regards-daemon/src/scheduler.rs`, `crates/regards-daemon/src/sender.rs`, `crates/regards-daemon/src/lib.rs`, `crates/regards-daemon/src/sync.rs`, `apps/desktop/src-tauri/src/background.rs`, `docs/adr/0019-send-while-off-in-1-1.md` |
| `app-actions` | `crates/regards-daemon/src/actions.rs`, `crates/regards-store/src/outbox.rs`, `apps/desktop/src/preview/stops.ts` |
| `hostile-html` | `crates/regards-core/src/html.rs`, `apps/desktop/src-tauri/src/mail_frame.rs`, `apps/desktop/src/ReadingPane.tsx`, `crates/regards-store/src/images.rs` |
| `tls` | `crates/regards-net/src/lib.rs`, `crates/regards-daemon/src/lib.rs`, `crates/regards-smtp/src/lib.rs`, `crates/regards-daemon/src/discover.rs`, `crates/regards-daemon/src/accounts.rs`, `docs/adr/0009-mail-protocol-stack.md`, `Cargo.toml` |
| `smart-inbox` | `crates/regards-core/src/smart.rs`, `crates/regards-store/src/smart.rs` |
| `search` | `crates/regards-core/src/search.rs`, `crates/regards-store/src/search.rs`, `crates/regards-daemon/src/search.rs`, `crates/regards-daemon/src/mail.rs` |
| `app-reading` | `apps/desktop/src/preview/stops.ts` |
| `autoconfig` | `crates/regards-core/src/autoconfig.rs`, `crates/regards-daemon/src/discover.rs`, `crates/regards-ispdb/src/lib.rs` |
| `oauth` | `crates/regards-core/src/oauth.rs`, `crates/regards-daemon/src/oauth.rs`, `crates/regards-net/src/loopback.rs`, `crates/regards-imap/src/lib.rs`, `docs/oauth-setup.md`, `README.md` |
| `agents` | `crates/regards-cli/src/mcp.rs`, `crates/regards-cli/src/tools.rs`, `crates/regards-cli/src/commands.rs`, `crates/regards-ipc/src/protocol.rs` |
| `access-levels` | `crates/regards-core/src/agents.rs`, `crates/regards-daemon/src/access.rs`, `crates/regards-daemon/src/holds.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/audit.rs`, `crates/regards-daemon/src/actions.rs`, `docs/agents.md` |
| `desktop` | `apps/desktop/src-tauri/src/main.rs`, `apps/desktop/src-tauri/src/drops.rs`, `apps/desktop/package.json`, `apps/desktop/src/i18n.ts`, `README.md` |
| `app-agents` | `crates/regards-daemon/src/discover.rs`, `apps/desktop/src/preview/stops.ts` |
| `check-3` | `crates/regards-daemon/src/actions.rs`, `crates/regards-daemon/src/queue.rs`, `crates/regards-store/src/outbox.rs`, `crates/regards-daemon/src/sender.rs` |
| `testing` | `crates/regards-core/tests/malformed.rs`, `crates/regards-imap/tests/hostile.rs`, `crates/regards-imap/tests/login.rs`, `crates/regards-daemon/tests/live.rs`, `crates/regards-daemon/tests/support/proxy.rs`, `README.md`, `apps/desktop/package.json` |
| `ci` | `.github/workflows/ci.yml`, `deny.toml`, `apps/desktop/scripts/check-version.mjs`, `CONTRIBUTING.md` |
| `clean-room` | `CONTRIBUTING.md`, `docs/adr/0001-clean-room-policy.md`, `docs/adr/0004-licensing-and-trademark.md`, `README.md`, `deny.toml`, `Cargo.toml`, `crates/regards-net/tests/egress.rs` |
| `full-journey` | `crates/regards-imap/src/conn.rs`, `crates/regards-daemon/src/push.rs`, `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/feed.rs`, `crates/regards-daemon/src/search.rs`, `crates/regards-daemon/src/mail.rs`, `crates/regards-daemon/src/compose.rs`, `crates/regards-store/src/search.rs`, `crates/regards-store/src/messages.rs`, `apps/desktop/src/layout.ts` |
| `recap-9` | `crates/regards-daemon/tests/live.rs` |
| `quiz-quality` | `crates/regards-daemon/tests/live.rs`, `crates/regards-imap/tests/hostile.rs`, `crates/regards-net/tests/egress.rs` |
| `glossary` | `docs/adr/0006-local-ipc-and-security.md`, `crates/regards-imap/src/conn.rs` |
| `exercises` | `crates/regards-cli/src/main.rs`, `crates/regards-core/src/paths.rs`, `crates/regards-ipc/src/launcher.rs`, `crates/regards-store/src/blobs.rs`, `spikes/imap-trial/README.md`, `apps/desktop/package.json`, `apps/desktop/vite.config.ts`, `apps/desktop/src/preview/main.tsx`, `apps/desktop/src/preview/mock.ts`, `crates/regards-core/src/smart.rs`, `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/session.rs` |
