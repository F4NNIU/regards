# Where each slide comes from

Each row names the files a slide was checked against: the code, the decisions
in `docs/adr/`, and the workflows. When one of them changes, the slide may be
out of date. `node docs/course/tools/facts.mjs --deck inside` lists those
slides, comparing with the commit on the cover. A folder stands for every file
in it.

Slides without a row (the cover, the map, the part openings and the closing)
only repeat what other slides say: read them again when a slide of their part
changes.

| Slide | Files |
| --- | --- |
| `repo-map` | `README.md`, `CONTRIBUTING.md`, `Cargo.toml`, `docs/adr/README.md`, `deny.toml`, `about.toml`, `.github/workflows/`, `apps/desktop/scripts/`, `website/`, `spikes/imap-trial/` |
| `crate-graph` | `Cargo.toml`, `crates/regards-cli/Cargo.toml`, `crates/regards-daemon/Cargo.toml`, `crates/regards-ipc/Cargo.toml`, `crates/regards-store/Cargo.toml`, `crates/regards-imap/Cargo.toml`, `crates/regards-smtp/Cargo.toml`, `crates/regards-net/Cargo.toml`, `crates/regards-vault/Cargo.toml`, `crates/regards-ispdb/Cargo.toml`, `crates/regards-core/Cargo.toml`, `apps/desktop/src-tauri/Cargo.toml`, `crates/regards-net/tests/egress.rs`, `docs/adr/0009-mail-protocol-stack.md` |
| `toolchain` | `rust-toolchain.toml`, `.github/workflows/ci.yml`, `README.md`, `CONTRIBUTING.md`, `apps/desktop/package.json`, `docs/adr/0013-cross-platform-support.md` |
| `dev-loop` | `README.md`, `crates/regards-core/src/paths.rs`, `crates/regards-cli/src/main.rs`, `apps/desktop/vite.config.ts`, `apps/desktop/src/preview/mock.ts` |
| `data-dir-code` | `crates/regards-core/src/paths.rs`, `crates/regards-ipc/src/endpoint.rs`, `crates/regards-daemon/src/lib.rs` |
| `logs` | `crates/regards-cli/src/logging.rs`, `crates/regards-ipc/src/launcher.rs`, `crates/regards-net/src/connlog.rs`, `apps/desktop/src-tauri/src/applog.rs`, `apps/desktop/src-tauri/src/support.rs` |
| `daemon-main` | `crates/regards-cli/src/main.rs`, `crates/regards-daemon/src/lib.rs`, `docs/adr/0005-process-model.md` |
| `state-struct` | `crates/regards-daemon/src/lib.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/draft_sync.rs` |
| `tasks-map` | `crates/regards-daemon/src/lib.rs`, `crates/regards-daemon/src/push.rs`, `crates/regards-daemon/src/backfill.rs`, `crates/regards-daemon/src/queue.rs`, `crates/regards-daemon/src/sender.rs`, `crates/regards-daemon/src/scheduler.rs`, `crates/regards-daemon/src/search.rs`, `crates/regards-daemon/src/prefetch.rs`, `crates/regards-daemon/src/cleanup.rs`, `crates/regards-daemon/src/audit.rs`, `docs/adr/0011-scheduled-work.md` |
| `single-instance` | `crates/regards-daemon/src/lib.rs`, `crates/regards-ipc/src/launcher.rs`, `crates/regards-ipc/src/endpoint.rs`, `apps/desktop/src-tauri/src/main.rs`, `apps/desktop/src-tauri/src/background.rs`, `docs/adr/0006-local-ipc-and-security.md`, `docs/adr/0017-send-when-off-relay-in-v1.md` |
| `db-access` | `crates/regards-store/src/lib.rs`, `crates/regards-daemon/src/draft_sync.rs`, `docs/adr/0008-storage-and-search.md`, `docs/adr/0007-state-model-intents-undo.md` |
| `errors-code` | `crates/regards-ipc/src/protocol.rs`, `crates/regards-ipc/src/client.rs`, `crates/regards-daemon/src/accounts.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/sender.rs`, `crates/regards-daemon/src/holds.rs`, `crates/regards-daemon/src/limits.rs`, `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/oauth.rs`, `crates/regards-daemon/src/lib.rs`, `crates/regards-net/src/lib.rs`, `crates/regards-imap/src/lib.rs`, `crates/regards-smtp/src/lib.rs`, `crates/regards-store/src/lib.rs`, `crates/regards-vault/src/lib.rs`, `apps/desktop/src-tauri/src/main.rs`, `docs/adr/0006-local-ipc-and-security.md` |
| `ipc-wire` | `crates/regards-ipc/src/transport/`, `crates/regards-ipc/src/framing.rs`, `crates/regards-ipc/src/client.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-core/src/paths.rs`, `crates/regards-net/src/loopback.rs`, `docs/adr/0006-local-ipc-and-security.md` |
| `jsonrpc-wire` | `crates/regards-ipc/src/protocol.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/access.rs`, `docs/adr/0006-local-ipc-and-security.md` |
| `method-map` | `crates/regards-ipc/src/protocol.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/limits.rs` |
| `add-method` | `crates/regards-ipc/src/protocol.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/actions.rs`, `crates/regards-store/src/marks.rs`, `crates/regards-store/src/smart.rs`, `apps/desktop/src-tauri/src/main.rs`, `apps/desktop/src/accounts.ts`, `apps/desktop/src/preview/mock.ts`, `docs/adr/0006-local-ipc-and-security.md` |
| `change-feed-code` | `crates/regards-store/src/lib.rs`, `crates/regards-daemon/src/feed.rs`, `crates/regards-daemon/src/session.rs`, `apps/desktop/src-tauri/src/main.rs`, `apps/desktop/src/changes.ts`, `docs/adr/0007-state-model-intents-undo.md` |
| `principals-code` | `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/access.rs`, `crates/regards-daemon/src/audit.rs`, `crates/regards-daemon/src/limits.rs`, `apps/desktop/src-tauri/src/main.rs`, `docs/adr/0006-local-ipc-and-security.md` |
| `store-crate` | `crates/regards-store/src/lib.rs`, `crates/regards-store/src/messages.rs`, `crates/regards-daemon/src/cleanup.rs`, `crates/regards-daemon/src/search.rs`, `crates/regards-daemon/src/mail.rs`, `docs/adr/0005-process-model.md`, `docs/adr/0007-state-model-intents-undo.md` |
| `schema-groups` | `crates/regards-store/migrations/`, `docs/adr/0010-operation-queue-and-send-pipeline.md` |
| `migrations-code` | `crates/regards-store/src/migrate.rs`, `crates/regards-store/migrations/`, `docs/adr/0008-storage-and-search.md` |
| `blobs-code` | `crates/regards-store/src/blobs.rs`, `crates/regards-daemon/src/cleanup.rs`, `crates/regards-daemon/src/mail.rs`, `crates/regards-daemon/src/compose.rs`, `crates/regards-daemon/src/prefetch.rs`, `docs/adr/0008-storage-and-search.md` |
| `search-code` | `crates/regards-core/src/search.rs`, `crates/regards-store/src/search.rs`, `crates/regards-daemon/src/search.rs`, `crates/regards-ipc/src/protocol.rs`, `docs/adr/0008-storage-and-search.md` |
| `vault-code` | `crates/regards-vault/src/lib.rs`, `crates/regards-vault/Cargo.toml`, `crates/regards-core/src/secret.rs`, `crates/regards-daemon/src/accounts.rs`, `crates/regards-daemon/src/oauth.rs`, `crates/regards-daemon/src/assistant.rs`, `crates/regards-daemon/src/erase.rs`, `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/sender.rs`, `docs/privacy.md`, `docs/adr/0008-storage-and-search.md` |
| `imap-crate-code` | `crates/regards-imap/src/lib.rs`, `crates/regards-imap/src/messages.rs`, `crates/regards-imap/src/conn.rs`, `crates/regards-imap/Cargo.toml`, `docs/adr/0009-mail-protocol-stack.md` |
| `sync-plan-code` | `crates/regards-daemon/src/sync.rs`, `crates/regards-imap/src/messages.rs`, `crates/regards-store/src/messages.rs` |
| `sync-fetch` | `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/details.rs`, `crates/regards-daemon/src/mail.rs`, `crates/regards-daemon/src/prefetch.rs`, `crates/regards-daemon/src/backfill.rs`, `crates/regards-daemon/src/lib.rs` |
| `push-code` | `crates/regards-daemon/src/push.rs`, `crates/regards-imap/src/conn.rs`, `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/accounts.rs` |
| `sync-errors` | `crates/regards-daemon/src/sync.rs`, `crates/regards-daemon/src/oauth.rs`, `crates/regards-daemon/src/queue.rs`, `crates/regards-imap/src/lib.rs`, `docs/adr/0018-modern-minimal-v1.md` |
| `sync-tests` | `crates/regards-daemon/tests/`, `crates/regards-imap/tests/`, `.github/workflows/ci.yml`, `spikes/imap-trial/README.md` |
| `action-code` | `crates/regards-daemon/src/actions.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-store/src/lib.rs`, `crates/regards-store/src/operations.rs`, `crates/regards-ipc/src/protocol.rs`, `docs/adr/0007-state-model-intents-undo.md` |
| `op-executor-code` | `crates/regards-daemon/src/queue.rs`, `crates/regards-imap/src/messages.rs`, `docs/adr/0010-operation-queue-and-send-pipeline.md` |
| `undo-code` | `crates/regards-store/src/undo.rs`, `crates/regards-store/migrations/0045_undo_outcome.sql`, `crates/regards-daemon/src/actions.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/audit.rs`, `apps/desktop/src/UndoToast.tsx`, `docs/adr/0007-state-model-intents-undo.md` |
| `outbox-code` | `crates/regards-store/src/outbox.rs`, `crates/regards-daemon/src/sender.rs`, `docs/adr/0010-operation-queue-and-send-pipeline.md` |
| `smtp-code` | `crates/regards-smtp/src/lib.rs`, `crates/regards-daemon/src/sender.rs`, `docs/adr/0009-mail-protocol-stack.md` |
| `mime-code` | `crates/regards-core/src/compose.rs`, `crates/regards-daemon/src/compose.rs`, `crates/regards-daemon/src/sender.rs`, `Cargo.lock`, `docs/adr/0010-operation-queue-and-send-pipeline.md` |
| `scheduler-code` | `crates/regards-daemon/src/scheduler.rs`, `crates/regards-daemon/src/sender.rs`, `crates/regards-daemon/src/lib.rs`, `crates/regards-store/src/marks.rs`, `crates/regards-store/src/outbox.rs`, `docs/adr/0011-scheduled-work.md` |
| `mcp-code` | `crates/regards-cli/src/mcp.rs`, `crates/regards-cli/src/tools.rs`, `crates/regards-daemon/src/session.rs`, `docs/adr/0012-agent-gateway.md`, `docs/agents.md` |
| `access-code` | `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/holds.rs`, `crates/regards-daemon/src/limits.rs`, `crates/regards-daemon/src/compose.rs`, `crates/regards-daemon/src/accounts.rs`, `crates/regards-daemon/src/actions.rs`, `crates/regards-store/src/agent_sends.rs` |
| `add-tool` | `crates/regards-cli/src/tools.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/tests/agents.rs` |
| `tauri-code` | `apps/desktop/src-tauri/src/main.rs`, `apps/desktop/src-tauri/capabilities/default.json`, `apps/desktop/src-tauri/src/background.rs`, `apps/desktop/src-tauri/src/notify.rs`, `apps/desktop/src-tauri/src/lang.rs`, `apps/desktop/src-tauri/src/updates.rs`, `apps/desktop/src-tauri/src/links.rs`, `apps/desktop/src-tauri/src/mail_frame.rs`, `apps/desktop/src-tauri/src/system.rs` |
| `react-code` | `apps/desktop/src/main.tsx`, `apps/desktop/src/App.tsx`, `apps/desktop/src/accounts.ts`, `apps/desktop/src/mail.ts`, `apps/desktop/src/changes.ts`, `docs/adr/0007-state-model-intents-undo.md` |
| `i18n-code` | `apps/desktop/src/i18n.ts`, `apps/desktop/src/i18n-fr.ts`, `apps/desktop/src/i18n-zh.ts`, `apps/desktop/src/i18n.test.ts`, `apps/desktop/src/i18n-daemon.ts`, `apps/desktop/src-tauri/src/lang.rs` |
| `preview-code` | `apps/desktop/src/preview/main.tsx`, `apps/desktop/src/preview/mock.ts`, `apps/desktop/src/preview/stops.ts`, `docs/course/tools/capture.mjs`, `docs/adr/0006-local-ipc-and-security.md` |
| `tests-map` | `crates/regards-daemon/tests/`, `crates/regards-imap/tests/`, `crates/regards-smtp/tests/`, `apps/desktop/vitest.config.ts`, `apps/desktop/src/test-setup.ts`, `.github/workflows/ci.yml` |
| `ci-code` | `.github/workflows/ci.yml`, `.github/workflows/website.yml`, `apps/desktop/scripts/check-version.mjs` |
| `deps-code` | `deny.toml`, `CONTRIBUTING.md`, `docs/adr/0002-technology-stack.md`, `crates/regards-ispdb/README.md`, `crates/regards-net/tests/egress.rs`, `apps/desktop/src-tauri/Cargo.toml`, `about.toml`, `.github/workflows/ci.yml` |
| `release-code` | `.github/workflows/release.yml`, `docs/releasing.md`, `docs/code-signing.md`, `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/scripts/check-version.mjs`, `apps/desktop/scripts/sidecar.mjs`, `apps/desktop/scripts/update-manifest.mjs` |
| `adr-code` | `docs/adr/README.md`, `CONTRIBUTING.md`, `docs/adr/0020-voice-and-notes.md`, `docs/adr/0016-v1-scope-imap-only.md`, `docs/adr/0018-modern-minimal-v1.md` |
| `pr-rules` | `CONTRIBUTING.md`, `docs/adr/0001-clean-room-policy.md`, `docs/adr/0004-licensing-and-trademark.md`, `docs/adr/0020-voice-and-notes.md`, `docs/adr/0021-signatures.md`, `website/README.md`, `website/build.mjs`, `apps/desktop/src/i18n.test.ts` |
| `first-pr` | `CONTRIBUTING.md`, `crates/regards-daemon/src/mail.rs`, `.github/workflows/ci.yml` |
| `trace` | `apps/desktop/src/compose.ts`, `apps/desktop/src-tauri/src/main.rs`, `crates/regards-daemon/src/session.rs`, `crates/regards-daemon/src/compose.rs`, `crates/regards-core/src/compose.rs`, `crates/regards-store/src/outbox.rs`, `crates/regards-daemon/src/feed.rs`, `crates/regards-daemon/src/sender.rs`, `crates/regards-smtp/src/lib.rs`, `crates/regards-daemon/src/sync.rs`, `crates/regards-store/src/messages.rs`, `crates/regards-daemon/src/push.rs`, `crates/regards-daemon/src/holds.rs` |
