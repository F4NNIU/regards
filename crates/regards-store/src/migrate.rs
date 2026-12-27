//! Schema migrations: forward-only SQL embedded in the binary, with a backup
//! of the database before any migration of existing data (ADR-0008 §3).

use crate::StoreError;
use rusqlite::Connection;
use rusqlite_migration::{M, MigrationDefinitionError, Migrations};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Every migration, in order. Append only; never edit a merged migration.
const MIGRATIONS: &[M<'static>] = &[
    M::up(include_str!("../migrations/0001_accounts.sql")),
    M::up(include_str!("../migrations/0002_mailboxes.sql")),
    M::up(include_str!("../migrations/0003_messages.sql")),
    M::up(include_str!("../migrations/0004_message_blobs.sql")),
    M::up(include_str!("../migrations/0005_operations.sql")),
    M::up(include_str!("../migrations/0006_moves_and_undo.sql")),
    M::up(include_str!("../migrations/0007_threads.sql")),
    M::up(include_str!("../migrations/0008_delete_forever.sql")),
    M::up(include_str!("../migrations/0009_drafts_outbox.sql")),
    M::up(include_str!("../migrations/0010_draft_attachments.sql")),
    M::up(include_str!("../migrations/0011_draft_html.sql")),
    M::up(include_str!("../migrations/0012_marks.sql")),
    M::up(include_str!("../migrations/0013_send_later.sql")),
    M::up(include_str!("../migrations/0014_reminders.sql")),
    M::up(include_str!("../migrations/0015_notices.sql")),
    M::up(include_str!("../migrations/0016_identities.sql")),
    M::up(include_str!("../migrations/0017_smart_inbox.sql")),
    M::up(include_str!("../migrations/0018_list_details.sql")),
    M::up(include_str!("../migrations/0019_screening.sql")),
    M::up(include_str!("../migrations/0020_templates.sql")),
    M::up(include_str!("../migrations/0021_draft_sync.sql")),
    M::up(include_str!("../migrations/0022_search.sql")),
    M::up(include_str!("../migrations/0023_agent_access.sql")),
    M::up(include_str!("../migrations/0024_agent_audit.sql")),
    M::up(include_str!("../migrations/0025_agent_changes.sql")),
    M::up(include_str!("../migrations/0026_holds.sql")),
    M::up(include_str!("../migrations/0027_inline_images.sql")),
    M::up(include_str!("../migrations/0028_agent_send_window.sql")),
    M::up(include_str!("../migrations/0029_sender_images.sql")),
    M::up(include_str!("../migrations/0030_arrivals.sql")),
    M::up(include_str!("../migrations/0031_auto_copy.sql")),
    M::up(include_str!("../migrations/0032_people.sql")),
    M::up(include_str!("../migrations/0033_voice_notes.sql")),
    M::up(include_str!("../migrations/0034_signatures.sql")),
    M::up(include_str!("../migrations/0035_people_forgotten.sql")),
    M::up(include_str!("../migrations/0036_saved_searches.sql")),
    M::up(include_str!("../migrations/0037_labels.sql")),
    M::up(include_str!("../migrations/0038_message_files.sql")),
    M::up(include_str!("../migrations/0039_signature_html.sql")),
    M::up(include_str!("../migrations/0040_template_recipients_files.sql")),
    M::up(include_str!("../migrations/0041_mute.sql")),
    M::up(include_str!("../migrations/0042_snooze_quiet.sql")),
    M::up(include_str!("../migrations/0043_priority_conversation.sql")),
    M::up(include_str!("../migrations/0044_calendar_method.sql")),
    M::up(include_str!("../migrations/0045_undo_outcome.sql")),
    M::up(include_str!("../migrations/0046_agent_sends.sql")),
    M::up(include_str!("../migrations/0047_forward_thread.sql")),
    M::up(include_str!("../migrations/0048_awaits_target.sql")),
    M::up(include_str!("../migrations/0049_draft_auto_copy.sql")),
    M::up(include_str!("../migrations/0050_account_routes.sql")),
    M::up(include_str!("../migrations/0051_access_requests.sql")),
    M::up(include_str!("../migrations/0052_contacts.sql")),
    M::up(include_str!("../migrations/0053_contact_imports.sql")),
    M::up(include_str!("../migrations/0054_contact_addresses.sql")),
    M::up(include_str!("../migrations/0055_rules.sql")),
    M::up(include_str!("../migrations/0056_mailbox_role_choices.sql")),
    M::up(include_str!("../migrations/0057_signature_holds.sql")),
    M::up(include_str!("../migrations/0058_sent_copies.sql")),
    M::up(include_str!("../migrations/0059_preview_markdown.sql")),
    M::up(include_str!("../migrations/0060_draft_parts.sql")),
    M::up(include_str!("../migrations/0061_agent_files.sql")),
    M::up(include_str!("../migrations/0062_held_messages.sql")),
];

/// Backups kept before older ones are deleted.
const BACKUPS_KEPT: usize = 3;

pub(crate) fn migrations() -> Migrations<'static> {
    Migrations::from_slice(MIGRATIONS)
}

/// Bring `conn` to the latest schema, backing it up first when it already holds data.
pub(crate) fn to_latest(conn: &mut Connection, backups: &Path) -> Result<(), StoreError> {
    run(&migrations(), conn, backups)
}

pub(crate) fn run(migrations: &Migrations<'_>, conn: &mut Connection, backups: &Path) -> Result<(), StoreError> {
    let pending = migrations.pending_migrations(conn)?;
    if pending < 0 {
        return Err(StoreError::TooNew);
    }
    if pending == 0 {
        return Ok(());
    }
    let from: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if from > 0 {
        let backup = backup(conn, backups, from)?;
        tracing::info!(from, pending, backup = %backup.display(), "migrating the database");
    }
    migrations.to_latest(conn).map_err(|error| match error {
        rusqlite_migration::Error::MigrationDefinition(MigrationDefinitionError::DatabaseTooFarAhead) => {
            StoreError::TooNew
        }
        other => other.into(),
    })
}

/// Copy the database with `VACUUM INTO`, then keep only the newest backups.
fn backup(conn: &Connection, dir: &Path, version: i64) -> Result<PathBuf, StoreError> {
    std::fs::create_dir_all(dir)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = dir.join(format!("mail-v{version}-{stamp}.db"));
    conn.execute("VACUUM INTO ?1", [path.to_string_lossy()])?;

    // Anything beyond the newest few is removed, best effort.
    for old in backups(dir)?.iter().rev().skip(BACKUPS_KEPT) {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// The backups in `dir`, oldest first by the time in their names: removing
/// an account from one changes its file's time.
fn backups(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found: Vec<(u128, PathBuf)> = std::fs::read_dir(dir)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter_map(|path| {
            let name = path
                .file_name()?
                .to_str()?
                .strip_prefix("mail-v")?
                .strip_suffix(".db")?;
            let taken = name.split_once('-')?.1.parse().ok()?;
            Some((taken, path))
        })
        .collect();
    found.sort();
    Ok(found.into_iter().map(|(_, path)| path).collect())
}

/// Take an account the person removed out of the backups too, with all its
/// mail. A backup it cannot be taken out of is deleted.
pub(crate) fn forget_in_backups(dir: &Path, account_id: &str) -> Result<(), StoreError> {
    let backups = match backups(dir) {
        Ok(backups) => backups,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for backup in backups {
        let forget = || -> rusqlite::Result<()> {
            let conn = Connection::open_with_flags(&backup, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            conn.pragma_update(None, "foreign_keys", true)?;
            conn.pragma_update(None, "secure_delete", true)?;
            conn.execute("DELETE FROM accounts WHERE id = ?1", [account_id])?;
            Ok(())
        };
        if let Err(error) = forget() {
            tracing::warn!(%error, backup = %backup.display(), "a removed account's backup is deleted whole");
            std::fs::remove_file(&backup)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_valid() {
        migrations().validate().unwrap();
    }

    #[test]
    fn a_version_1_database_upgrades_with_a_backup_and_keeps_its_accounts() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..1]), &mut conn, &backups).unwrap();
        conn.execute(
            "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
             imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
             VALUES ('a', 'Ada', 'ada@example.test', 'password', 'ada', 'a/mail-password', 'h', 993, 'tls', 'h', 587, \
             'starttls', 0, 0)",
            [],
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
        let accounts: i64 = conn
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(accounts, 1);
        assert_eq!(
            std::fs::read_dir(&backups).unwrap().count(),
            1,
            "a backup of the v1 database"
        );
    }

    #[test]
    fn a_removed_account_leaves_the_backups_too() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        forget_in_backups(&backups, "a").unwrap();
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..3]), &mut conn, &backups).unwrap();
        for id in ["a", "b"] {
            conn.execute_batch(&format!(
                "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
                 imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
                 VALUES ('{id}', 'Ada', '{id}@example.test', 'password', 'ada', '{id}/mail-password', 'h', 993, 'tls', \
                 'h', 587, 'starttls', 0, 0); \
                 INSERT INTO mailboxes (account_id, remote_name, name, selectable) VALUES ('{id}', x'01', 'INBOX', 1); \
                 INSERT INTO messages (mailbox_id, uid, received_at, subject) \
                 VALUES (last_insert_rowid(), 1, 10, 'the secret of {id}');"
            ))
            .unwrap();
        }
        to_latest(&mut conn, &backups).unwrap();
        std::fs::write(
            backups.join("mail-v2-1.db"),
            b"not a database, and longer than a header would be",
        )
        .unwrap();
        std::fs::write(backups.join("notes.db"), b"not ours").unwrap();

        forget_in_backups(&backups, "a").unwrap();
        let left = super::backups(&backups).unwrap();
        assert_eq!(left.len(), 1, "the unreadable one is gone");
        assert!(backups.join("notes.db").exists());
        let bytes = std::fs::read(&left[0]).unwrap();
        let holds = |text: &str| bytes.windows(text.len()).any(|part| part == text.as_bytes());
        assert!(!holds("the secret of a") && !holds("a@example.test"));
        assert!(holds("the secret of b") && holds("b@example.test"));
    }

    #[test]
    fn people_already_written_with_are_counted_from_stored_mail() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..31]), &mut conn, &backups).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
             imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
             VALUES ('a', 'Ada', 'ada@example.test', 'password', 'ada', 'a/mail-password', 'h', 993, 'tls', 'h', 587, \
             'starttls', 0, 0); \
             INSERT INTO identities (account_id, name, email, is_default, created_at) VALUES ('a', 'Ada', 'Ada@Example.test', 1, 0); \
             INSERT INTO mailboxes (id, account_id, remote_name, name, selectable) VALUES (1, 'a', x'01', 'INBOX', 1); \
             INSERT INTO messages (mailbox_id, uid, received_at, from_name, from_address, to_json) \
             VALUES (1, 1, 10, 'Lena Okafor', 'Lena@Example.net', '[{\"name\":\"Ada\",\"address\":\"ada@example.test\"}]'); \
             INSERT INTO messages (mailbox_id, uid, received_at, from_name, from_address, to_json, cc_json) \
             VALUES (1, 2, 20, 'Ada', 'ada@example.test', '[{\"name\":\"Bob\",\"address\":\"bob@example.net\"}]', \
             '[{\"name\":\"Lena\",\"address\":\"lena@example.net\"}]');",
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        let mut rows = conn
            .prepare("SELECT address, name, sent, received, last_at FROM people ORDER BY address")
            .unwrap();
        let people: Vec<(String, Option<String>, i64, i64, i64)> = rows
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            people,
            [
                ("bob@example.net".into(), Some("Bob".into()), 1, 0, 20),
                ("lena@example.net".into(), Some("Lena Okafor".into()), 1, 1, 20),
            ],
            "the account's own address is nobody to suggest"
        );
    }

    #[test]
    fn the_outbox_rebuild_keeps_queued_messages() {
        // Migration 13 rebuilds the outbox; foreign keys are on, as in the store.
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..12]), &mut conn, &backups).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
             imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
             VALUES ('a', 'Ada', 'ada@example.test', 'password', 'ada', 'a/mail-password', 'h', 993, 'tls', 'h', 587, \
             'starttls', 0, 0); \
             INSERT INTO drafts (id, account_id, created_at, updated_at) VALUES (7, 'a', 0, 0); \
             INSERT INTO outbox (id, account_id, draft_id, message_id, subject, recipients_json, envelope_from, \
             envelope_to, mime, mime_sha256, state, undo_until, next_attempt_at, attempts, created_at) \
             VALUES (3, 'a', 7, 'm@example.test', 'Hi', '[]', 'ada@example.test', '[\"b@example.test\"]', \
             x'00', 'h', 'failed', 5, 6, 2, 1);",
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        let row: (i64, Option<i64>, String, Option<i64>, String, i64) = conn
            .query_row(
                "SELECT id, draft_id, state, send_at, executor, attempts FROM outbox",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .unwrap();
        assert_eq!(row, (3, Some(7), "failed".into(), None, "device".into(), 2));
        let broken: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(broken, 0);
        // The rebuilt table's foreign keys act as before.
        conn.execute("DELETE FROM drafts WHERE id = 7", []).unwrap();
        let draft: Option<i64> = conn.query_row("SELECT draft_id FROM outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(draft, None, "ON DELETE SET NULL still holds");
    }

    #[test]
    fn a_message_whose_sent_copy_is_still_to_do_survives_the_rebuild_and_its_notices_stay() {
        // Migration 58 rebuilds the outbox and the notices (#494).
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..57]), &mut conn, &backups).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
             imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
             VALUES ('a', 'Ada', 'ada@example.test', 'password', 'ada', 'a/mail-password', 'h', 993, 'tls', 'h', 587, \
             'starttls', 0, 0); \
             INSERT INTO outbox (id, account_id, message_id, subject, recipients_json, envelope_from, envelope_to, \
             mime, mime_sha256, state, undo_until, next_attempt_at, attempts, server_reply, sent_at, created_at, \
             by_agent) \
             VALUES (3, 'a', 'm@example.test', 'Hi', '[]', 'ada@example.test', '[\"b@example.test\"]', \
             x'0102', 'h', 'sent', 5, 6, 4, '250 ok', 7, 1, 1); \
             INSERT INTO notices (account_id, kind, outbox_id, created_at) VALUES ('a', 'send_failed', 3, 1), \
             (NULL, 'agent_wants_access', NULL, 2);",
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        let row: (String, i64, i64, Vec<u8>, Option<String>, Option<i64>, bool) = conn
            .query_row(
                "SELECT state, attempts, copy_attempts, mime, server_reply, sent_at, by_agent FROM outbox WHERE id = 3",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            row,
            ("sent".into(), 4, 0, vec![1, 2], Some("250 ok".into()), Some(7), true)
        );
        let kinds: Vec<String> = conn
            .prepare("SELECT kind FROM notices ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(kinds, ["send_failed", "agent_wants_access"]);
        // The new state and notice are allowed.
        conn.execute_batch(
            "UPDATE outbox SET state = 'copy_failed' WHERE id = 3; \
             INSERT INTO notices (account_id, kind, outbox_id, created_at) VALUES ('a', 'copy_failed', 3, 3);",
        )
        .unwrap();
        let broken: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(broken, 0);
    }

    #[test]
    fn the_smart_inbox_knows_who_the_account_wrote_to_from_mail_already_stored() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..16]), &mut conn, &backups).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
             imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
             VALUES ('a', 'Ada', 'ada@example.test', 'password', 'ada', 'a/mail-password', 'h', 993, 'tls', 'h', 587, \
             'starttls', 0, 0); \
             INSERT INTO identities (account_id, name, email, is_default, created_at) \
             VALUES ('a', 'Ada', 'ada@example.test', 1, 0), ('a', 'Work', 'work@example.test', 0, 0); \
             INSERT INTO mailboxes (id, account_id, remote_name, name, selectable) VALUES (1, 'a', x'53656e74', 'Sent', 1); \
             INSERT INTO messages (mailbox_id, uid, received_at, from_address, to_json, cc_json) VALUES \
             (1, 1, 50, 'Ada@example.test', '[{\"name\":null,\"address\":\"Lena@example.net\"}]', \
              '[{\"name\":null,\"address\":\"bob@example.org\"}]'), \
             (1, 2, 30, 'work@example.test', '[{\"name\":null,\"address\":\"lena@example.net\"}]', '[]'), \
             (1, 3, 10, 'someone@else.test', '[{\"name\":null,\"address\":\"cy@example.org\"}]', '[]');",
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        let mut statement = conn
            .prepare("SELECT address, written_to_at FROM senders ORDER BY address")
            .unwrap();
        let senders: Vec<(String, i64)> = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        // Lena first written to at 30 (from the alias), Bob at 50; not Cy.
        assert_eq!(
            senders,
            [("bob@example.org".to_owned(), 50), ("lena@example.net".to_owned(), 30)]
        );
    }

    #[test]
    fn a_new_database_is_not_backed_up_but_an_existing_one_is() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();

        let v1 = Migrations::new(vec![M::up("CREATE TABLE a (x INTEGER) STRICT;")]);
        run(&v1, &mut conn, &backups).unwrap();
        assert!(!backups.exists(), "nothing to back up in a new database");
        conn.execute("INSERT INTO a VALUES (42)", []).unwrap();

        let v2 = Migrations::new(vec![
            M::up("CREATE TABLE a (x INTEGER) STRICT;"),
            M::up("CREATE TABLE b (y INTEGER) STRICT;"),
        ]);
        run(&v2, &mut conn, &backups).unwrap();
        let files: Vec<_> = std::fs::read_dir(&backups)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        let copy = Connection::open(&files[0]).unwrap();
        let x: i64 = copy.query_row("SELECT x FROM a", [], |r| r.get(0)).unwrap();
        assert_eq!(x, 42, "the backup holds the pre-migration data");

        // Running an older build against the newer database is refused.
        assert!(matches!(run(&v1, &mut conn, &backups), Err(StoreError::TooNew)));
    }

    #[test]
    fn each_addresss_signature_becomes_one_of_the_list_once() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..33]), &mut conn, &backups).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
             imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
             VALUES ('a', 'Ada', 'ada@example.test', 'password', 'ada', 'a/mail-password', 'h', 993, 'tls', 'h', 587, \
             'starttls', 0, 0); \
             INSERT INTO identities (id, account_id, name, email, signature, is_default, created_at) \
             VALUES (1, 'a', 'Ada', 'ada@example.test', 'Ada\nEngines Ltd', 1, 5), \
                    (2, 'a', 'Ada', 'ada@engines.test', 'Ada\nEngines Ltd', 0, 6), \
                    (3, 'a', 'Ada', 'ada@home.test', '  ', 0, 7);",
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        let signatures: Vec<(i64, String, String)> = conn
            .prepare("SELECT id, name, body FROM signatures")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(signatures.len(), 1, "the same text, once");
        let (id, name, body) = &signatures[0];
        assert_eq!((name.as_str(), body.as_str()), ("ada@example.test", "Ada\nEngines Ltd"));
        let defaults: Vec<Option<i64>> = conn
            .prepare("SELECT signature_id FROM identities ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(defaults, [Some(*id), Some(*id), None], "a blank one is none");
        assert!(
            conn.prepare("SELECT signature FROM identities").is_err(),
            "the old column is gone"
        );
    }

    #[test]
    fn address_books_outlive_their_server_and_sync_again_from_the_start() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..52]), &mut conn, &backups).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
             imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
             VALUES ('a', 'Ada', 'ada@example.test', 'password', 'ada', 'a/mail-password', 'h', 993, 'tls', 'h', 587, \
             'starttls', 0, 0); \
             INSERT INTO contact_sources (account_id, url, username, created_at) VALUES ('a', 'https://dav.test/', 'ada', 1); \
             INSERT INTO address_books (id, account_id, url, name, enabled, ctag, sync_token, sync_refused) \
             VALUES (7, 'a', 'https://dav.test/ab/', 'Friends', 0, 'c1', 't1', 1); \
             INSERT INTO contacts (id, book_id, href, name, card) VALUES (1, 7, 'lena.vcf', 'Lena', 'BEGIN:VCARD'); \
             INSERT INTO contact_emails (contact_id, position, address) VALUES (1, 0, 'lena@example.test');",
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        let kept: (i64, String, Option<String>, bool, bool) = conn
            .query_row(
                "SELECT id, url, name, enabled, sync_refused FROM address_books",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(
            kept,
            (
                7,
                "https://dav.test/ab/".to_owned(),
                Some("Friends".to_owned()),
                false,
                true
            ),
            "the book and the person's choice stay"
        );
        let cleared: (Option<String>, Option<String>, Option<i64>) = conn
            .query_row("SELECT ctag, sync_token, imported_at FROM address_books", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(
            cleared,
            (None, None, None),
            "how it was last synced does not; it is a server's"
        );
        let cards: i64 = conn
            .query_row("SELECT COUNT(*) FROM contacts", [], |r| r.get(0))
            .unwrap();
        let emails: i64 = conn
            .query_row("SELECT COUNT(*) FROM contact_emails", [], |r| r.get(0))
            .unwrap();
        assert_eq!((cards, emails), (0, 0), "fetched again at the next pass");

        // A book without a server, whose cards still hang on it.
        conn.execute_batch(
            "DELETE FROM contact_sources; \
             INSERT INTO address_books (account_id, url, name, imported_at) VALUES ('a', 'file:friends.vcf', 'friends.vcf', 5); \
             INSERT INTO contacts (book_id, href, name, card) \
             SELECT id, 'card:0', 'Sam', 'BEGIN:VCARD' FROM address_books WHERE url = 'file:friends.vcf';",
        )
        .unwrap();
        let violations: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(violations, 0);
        conn.execute("DELETE FROM accounts", []).unwrap();
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM contacts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0, "an account takes its books and their cards with it");
    }

    #[test]
    fn undo_ids_are_kept_and_never_given_again() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..44]), &mut conn, &backups).unwrap();
        // One undo still open, and an agent's activity naming a later one that is gone.
        conn.execute_batch(
            "INSERT INTO undo_log (id, created_at, expires_at, description, inverse) VALUES (3, 1, 9, 'Archived', '{}'); \
             INSERT INTO agent_audit (at, session, client, method, args, decision, duration_ms, undo_id) \
             VALUES (1, 's', 'mcp', 'message.archive', '{}', 'allowed', 1, 7);",
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        let kept: (i64, String) = conn
            .query_row("SELECT id, description FROM undo_log", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(kept, (3, "Archived".to_owned()), "the open undo, as it was");
        conn.execute(
            "INSERT INTO undo_log (created_at, expires_at, description, inverse) VALUES (2, 9, 'Pinned', '{}')",
            [],
        )
        .unwrap();
        assert_eq!(conn.last_insert_rowid(), 8, "after the one the activity names");
        let undone_at: Option<i64> = conn
            .query_row("SELECT undone_at FROM agent_audit", [], |r| r.get(0))
            .unwrap();
        assert_eq!(undone_at, None);
    }

    #[test]
    fn previews_that_showed_markdown_are_read_again_keeping_their_paperclip() {
        let temp = tempfile::tempdir().unwrap();
        let backups = temp.path().join("backups");
        let mut conn = Connection::open(temp.path().join("mail.db")).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        run(&Migrations::from_slice(&MIGRATIONS[..58]), &mut conn, &backups).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, display_name, email, auth_kind, username, secret_key, imap_host, imap_port, \
             imap_security, smtp_host, smtp_port, smtp_security, created_at, position) \
             VALUES ('a', 'Ada', 'ada@example.test', 'password', 'ada', 'a/mail-password', 'h', 993, 'tls', 'h', 587, \
             'starttls', 0, 0); \
             INSERT INTO mailboxes (id, account_id, remote_name, name, selectable) VALUES (1, 'a', x'01', 'INBOX', 1); \
             INSERT INTO messages (mailbox_id, uid, received_at, to_json, has_attachments, files_read, preview) VALUES \
             (1, 1, 1, '[]', 0, 1, '[Acme](https://id.acme.example) # Confirm your address'), \
             (1, 2, 2, '[]', 1, 1, 'Your **invoice** is attached'), \
             (1, 3, 3, '[]', 0, 1, 'Lunch on Friday?'), \
             (1, 4, 4, '[]', 0, 1, NULL), \
             (1, 5, 5, '[]', NULL, NULL, NULL);",
        )
        .unwrap();

        to_latest(&mut conn, &backups).unwrap();
        assert_eq!(crate::messages::details_unknown(&conn, 1, 10).unwrap(), [5, 2, 1]);
        let paperclip: Option<bool> = conn
            .query_row("SELECT has_attachments FROM messages WHERE uid = 2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(paperclip, Some(true), "kept until read again");
        let tx = conn.transaction().unwrap();
        crate::messages::set_details(&tx, 1, 1, false, Some("Acme Confirm your address"), &[]).unwrap();
        tx.commit().unwrap();
        assert_eq!(crate::messages::details_unknown(&conn, 1, 10).unwrap(), [5, 2]);
    }
}
