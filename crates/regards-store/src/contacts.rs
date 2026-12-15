//! Contacts read from the person's CardDAV server (migration 0052,
//! ADR-0022): each mail account's server, its address books, and their
//! cards as the server sent them, with what Regards shows of each. An
//! account may also hold books imported from `.vcf` files (migration
//! 0053), which no server syncs.
//!
//! In the app every book serves every account: contacts are the person's.
//! For agents, only the books of accounts open to them (`accounts`).

use crate::StoreError;
use regards_core::search::fold;
use regards_core::vcard::{self, Card, Kind, Photo};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A mail account's contacts server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub account_id: String,
    pub url: String,
    pub home_url: Option<String>,
    pub username: String,
    /// Its own password in the vault; else the account's mail password.
    pub own_password: bool,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
    /// The login was refused: no more tries until it is entered again.
    pub needs_password: bool,
}

/// An address book found on a server, or imported from a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Book {
    pub id: i64,
    pub account_id: String,
    pub url: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub ctag: Option<String>,
    pub sync_token: Option<String>,
    pub sync_refused: bool,
    /// Its cards that are people (not groups).
    pub count: u32,
    /// When it was imported from a file; `None` for a server's book.
    pub imported_at: Option<i64>,
}

/// A phone number and its label, as kept in `contacts.phones`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Labelled {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A contact, as Regards shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub id: i64,
    pub account_id: String,
    pub book: Option<String>,
    pub name: Option<String>,
    pub nickname: Option<String>,
    pub organization: Option<String>,
    pub title: Option<String>,
    pub emails: Vec<Labelled>,
    pub phones: Vec<Labelled>,
    /// Postal addresses, each as one line.
    pub addresses: Vec<Labelled>,
    pub categories: Vec<String>,
    pub has_photo: bool,
}

fn accounts_json(accounts: Option<&[String]>) -> Option<String> {
    accounts.map(|ids| serde_json::to_string(ids).expect("strings always serialize"))
}

/// Save an account's server and login; the books found before stay.
/// A new login clears the last error and the refusal.
pub fn set_source(
    tx: &Transaction<'_>,
    account_id: &str,
    url: &str,
    home_url: Option<&str>,
    username: &str,
    own_password: bool,
    now: i64,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO contact_sources (account_id, url, home_url, username, own_password, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT (account_id) DO UPDATE SET url = excluded.url, home_url = excluded.home_url, \
             username = excluded.username, own_password = excluded.own_password, \
             last_error = NULL, needs_password = 0",
        params![account_id, url, home_url, username, own_password, now],
    )?;
    Ok(())
}

const SOURCE_COLUMNS: &str =
    "account_id, url, home_url, username, own_password, last_sync_at, last_error, needs_password";

fn source_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Source> {
    Ok(Source {
        account_id: row.get(0)?,
        url: row.get(1)?,
        home_url: row.get(2)?,
        username: row.get(3)?,
        own_password: row.get(4)?,
        last_sync_at: row.get(5)?,
        last_error: row.get(6)?,
        needs_password: row.get(7)?,
    })
}

pub fn source(conn: &Connection, account_id: &str) -> Result<Option<Source>, StoreError> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {SOURCE_COLUMNS} FROM contact_sources WHERE account_id = ?1"
        ))?
        .query_row([account_id], source_of)
        .optional()?)
}

/// Every account's server, in the order of the accounts.
pub fn sources(conn: &Connection) -> Result<Vec<Source>, StoreError> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {} FROM contact_sources s JOIN accounts a ON a.id = s.account_id ORDER BY a.position, a.created_at",
            SOURCE_COLUMNS
                .split(", ")
                .map(|column| format!("s.{column}"))
                .collect::<Vec<_>>()
                .join(", ")
        ))?
        .query_map([], source_of)?
        .collect::<Result<_, _>>()?)
}

/// Forget an account's server, its books and their cards. Whether it had
/// one. Books imported from files stay.
pub fn remove_source(tx: &Transaction<'_>, account_id: &str) -> Result<bool, StoreError> {
    tx.execute(
        "DELETE FROM address_books WHERE account_id = ?1 AND imported_at IS NULL",
        [account_id],
    )?;
    Ok(tx.execute("DELETE FROM contact_sources WHERE account_id = ?1", [account_id])? > 0)
}

/// Where the books are, found again.
pub fn set_home(tx: &Transaction<'_>, account_id: &str, home_url: &str) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE contact_sources SET home_url = ?2 WHERE account_id = ?1",
        params![account_id, home_url],
    )?;
    Ok(())
}

/// The end of a pass: when, and what went wrong if anything did.
pub fn note_pass(
    tx: &Transaction<'_>,
    account_id: &str,
    now: i64,
    error: Option<&str>,
    needs_password: bool,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE contact_sources SET last_sync_at = ?2, last_error = ?3, needs_password = ?4 \
         WHERE account_id = ?1",
        params![account_id, now, error, needs_password],
    )?;
    Ok(())
}

/// The books found on an account's server, by address, with their names:
/// new ones are added (used, unless `unused` says not), those gone are
/// removed with their cards, names are updated.
pub fn set_books(
    tx: &Transaction<'_>,
    account_id: &str,
    found: &[(String, Option<String>)],
    unused: impl Fn(&str) -> bool,
) -> Result<(), StoreError> {
    let known: Vec<String> = tx
        .prepare_cached("SELECT url FROM address_books WHERE account_id = ?1 AND imported_at IS NULL")?
        .query_map([account_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for url in &known {
        if !found.iter().any(|(own, _)| own == url) {
            tx.execute(
                "DELETE FROM address_books WHERE account_id = ?1 AND url = ?2",
                params![account_id, url],
            )?;
        }
    }
    for (url, name) in found {
        tx.execute(
            "INSERT INTO address_books (account_id, url, name, enabled) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (account_id, url) DO UPDATE SET name = excluded.name",
            params![account_id, url, name, !unused(url)],
        )?;
    }
    Ok(())
}

/// Use these books of an account's server, and not the others. The cards
/// of a book no longer used are removed; they come back when it is.
pub fn use_books(tx: &Transaction<'_>, account_id: &str, urls: &[String]) -> Result<(), StoreError> {
    let books = books(tx, account_id)?;
    for book in books {
        let wanted = urls.contains(&book.url);
        if wanted == book.enabled {
            continue;
        }
        tx.execute(
            "UPDATE address_books SET enabled = ?2, ctag = NULL, sync_token = NULL WHERE id = ?1",
            params![book.id, wanted],
        )?;
        if !wanted {
            tx.execute("DELETE FROM contacts WHERE book_id = ?1", [book.id])?;
        }
    }
    Ok(())
}

const BOOK_COLUMNS: &str = "b.id, b.account_id, b.url, b.name, b.enabled, b.ctag, b.sync_token, b.sync_refused, \
     (SELECT COUNT(*) FROM contacts c WHERE c.book_id = b.id AND c.kind <> 'group'), b.imported_at";

fn book_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Book> {
    Ok(Book {
        id: row.get(0)?,
        account_id: row.get(1)?,
        url: row.get(2)?,
        name: row.get(3)?,
        enabled: row.get(4)?,
        ctag: row.get(5)?,
        sync_token: row.get(6)?,
        sync_refused: row.get(7)?,
        count: row.get(8)?,
        imported_at: row.get(9)?,
    })
}

/// The books of an account's server, in the order found.
pub fn books(conn: &Connection, account_id: &str) -> Result<Vec<Book>, StoreError> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {BOOK_COLUMNS} FROM address_books b \
             WHERE b.account_id = ?1 AND b.imported_at IS NULL ORDER BY b.id"
        ))?
        .query_map([account_id], book_of)?
        .collect::<Result<_, _>>()?)
}

/// What a book imported from a file is known by: `file:` and its name.
pub fn import_url(file_name: &str) -> String {
    format!("file:{file_name}")
}

/// Import a file's cards (each its address in the book, its text, and what
/// was read of it) as one of an account's books, used. A file of the same
/// name imported before is replaced, cards and all. The book's id.
pub fn import_book(
    tx: &Transaction<'_>,
    account_id: &str,
    file_name: &str,
    cards: &[(String, String, Card)],
    now: i64,
) -> Result<i64, StoreError> {
    let id: i64 = tx.query_row(
        "INSERT INTO address_books (account_id, url, name, enabled, imported_at) VALUES (?1, ?2, ?3, 1, ?4) \
         ON CONFLICT (account_id, url) DO UPDATE SET name = excluded.name, enabled = 1, \
             imported_at = excluded.imported_at \
         RETURNING id",
        params![account_id, import_url(file_name), file_name, now],
        |row| row.get(0),
    )?;
    tx.execute("DELETE FROM contacts WHERE book_id = ?1", [id])?;
    for (href, raw, card) in cards {
        put(tx, id, href, None, raw, card, None)?;
    }
    Ok(id)
}

/// Remove a book imported from a file, with its cards. Whether there was one.
pub fn remove_import(tx: &Transaction<'_>, account_id: &str, url: &str) -> Result<bool, StoreError> {
    Ok(tx.execute(
        "DELETE FROM address_books WHERE account_id = ?1 AND url = ?2 AND imported_at IS NOT NULL",
        params![account_id, url],
    )? > 0)
}

/// Every account's books imported from files, in the order of the accounts,
/// then of their import.
pub fn imported(conn: &Connection) -> Result<Vec<Book>, StoreError> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {BOOK_COLUMNS} FROM address_books b JOIN accounts a ON a.id = b.account_id \
             WHERE b.imported_at IS NOT NULL ORDER BY a.position, a.created_at, b.id"
        ))?
        .query_map([], book_of)?
        .collect::<Result<_, _>>()?)
}

/// How a book's changes were last told.
pub fn set_book_state(
    tx: &Transaction<'_>,
    book_id: i64,
    ctag: Option<&str>,
    sync_token: Option<&str>,
    sync_refused: bool,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE address_books SET ctag = ?2, sync_token = ?3, sync_refused = ?4 WHERE id = ?1",
        params![book_id, ctag, sync_token, sync_refused],
    )?;
    Ok(())
}

/// Each card's ETag in a book, by href.
pub fn etags(conn: &Connection, book_id: i64) -> Result<HashMap<String, Option<String>>, StoreError> {
    Ok(conn
        .prepare_cached("SELECT href, etag FROM contacts WHERE book_id = ?1")?
        .query_map([book_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

/// Store a card as the server sent it (`raw`), and what Regards shows of
/// it (`card`). `photo` overrides the card's own: a linked picture the
/// daemon fetched.
pub fn put(
    tx: &Transaction<'_>,
    book_id: i64,
    href: &str,
    etag: Option<&str>,
    raw: &str,
    card: &Card,
    photo: Option<(&'static str, &[u8])>,
) -> Result<(), StoreError> {
    let kind = match card.kind {
        Kind::Individual => "individual",
        Kind::Group => "group",
        Kind::Organization => "organization",
        Kind::Location => "location",
    };
    let phones: Vec<Labelled> = card
        .phones
        .iter()
        .map(|phone| Labelled {
            value: phone.number.clone(),
            label: phone.label.clone(),
        })
        .collect();
    let addresses = addresses_of(card);
    let photo = photo.or(match &card.photo {
        Some(Photo::Inline { media_type, bytes }) => Some((*media_type, bytes.as_slice())),
        _ => None,
    });
    let id: i64 = tx.query_row(
        "INSERT INTO contacts (book_id, href, etag, uid, kind, name, nickname, organization, title, \
             phones, categories, photo, photo_type, card, addresses) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15) \
         ON CONFLICT (book_id, href) DO UPDATE SET etag = excluded.etag, uid = excluded.uid, \
             kind = excluded.kind, name = excluded.name, nickname = excluded.nickname, \
             organization = excluded.organization, title = excluded.title, phones = excluded.phones, \
             categories = excluded.categories, photo = excluded.photo, photo_type = excluded.photo_type, \
             card = excluded.card, addresses = excluded.addresses \
         RETURNING id",
        params![
            book_id,
            href,
            etag,
            card.uid,
            kind,
            card.name,
            card.nickname,
            card.organization,
            card.title,
            serde_json::to_string(&phones).expect("strings always serialize"),
            serde_json::to_string(&card.categories).expect("strings always serialize"),
            photo.map(|(_, bytes)| bytes),
            photo.map(|(media_type, _)| media_type),
            raw,
            serde_json::to_string(&addresses).expect("strings always serialize"),
        ],
        |row| row.get(0),
    )?;
    tx.execute("DELETE FROM contact_emails WHERE contact_id = ?1", [id])?;
    let mut statement =
        tx.prepare_cached("INSERT INTO contact_emails (contact_id, position, address, label) VALUES (?1, ?2, ?3, ?4)")?;
    for (position, email) in card.emails.iter().enumerate() {
        statement.execute(params![id, position as i64, email.address.to_lowercase(), email.label])?;
    }
    Ok(())
}

/// Remove these cards of a book (the server no longer has them).
pub fn remove(tx: &Transaction<'_>, book_id: i64, hrefs: &[String]) -> Result<usize, StoreError> {
    let mut statement = tx.prepare_cached("DELETE FROM contacts WHERE book_id = ?1 AND href = ?2")?;
    let mut removed = 0;
    for href in hrefs {
        removed += statement.execute(params![book_id, href])?;
    }
    Ok(removed)
}

const CONTACT_COLUMNS: &str = "c.id, b.account_id, b.name, c.name, c.nickname, c.organization, c.title, \
     c.phones, c.categories, c.photo IS NOT NULL, c.addresses, c.card";

/// A card's postal addresses, as stored.
fn addresses_of(card: &Card) -> Vec<Labelled> {
    card.addresses
        .iter()
        .map(|address| Labelled {
            value: address.text.clone(),
            label: address.label.clone(),
        })
        .collect()
}

fn contact_of(conn: &Connection, row: &rusqlite::Row<'_>) -> Result<Contact, StoreError> {
    let id: i64 = row.get(0)?;
    let phones: String = row.get(7)?;
    let categories: String = row.get(8)?;
    // Stored since migration 54; before it, read from the card itself.
    let addresses = match row.get::<_, Option<String>>(10)? {
        Some(json) => serde_json::from_str(&json).unwrap_or_default(),
        None => {
            let raw: String = row.get(11)?;
            vcard::parse(raw.as_bytes())
                .first()
                .map(addresses_of)
                .unwrap_or_default()
        }
    };
    let emails = conn
        .prepare_cached("SELECT address, label FROM contact_emails WHERE contact_id = ?1 ORDER BY position")?
        .query_map([id], |row| {
            Ok(Labelled {
                value: row.get(0)?,
                label: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Contact {
        id,
        account_id: row.get(1)?,
        book: row.get(2)?,
        name: row.get(3)?,
        nickname: row.get(4)?,
        organization: row.get(5)?,
        title: row.get(6)?,
        emails,
        phones: serde_json::from_str(&phones).unwrap_or_default(),
        addresses,
        categories: serde_json::from_str(&categories).unwrap_or_default(),
        has_photo: row.get(9)?,
    })
}

/// The contacts (not groups) with `address`, in books in use, of
/// `accounts` or every account.
pub fn lookup(conn: &Connection, address: &str, accounts: Option<&[String]>) -> Result<Vec<Contact>, StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT DISTINCT {CONTACT_COLUMNS} FROM contact_emails e \
         JOIN contacts c ON c.id = e.contact_id JOIN address_books b ON b.id = c.book_id \
         WHERE e.address = lower(trim(?1)) AND b.enabled = 1 AND c.kind <> 'group' \
         AND (?2 IS NULL OR b.account_id IN (SELECT value FROM json_each(?2))) \
         ORDER BY c.id"
    ))?;
    let mut rows = statement.query(params![address, accounts_json(accounts)])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(contact_of(conn, row)?);
    }
    Ok(found)
}

/// Up to `limit` contacts (not groups) whose name, nickname, organization
/// or an address has a word starting with what is typed (accents and case
/// aside), names first. Every one, by name, when nothing is typed.
pub fn search(
    conn: &Connection,
    typed: &str,
    accounts: Option<&[String]>,
    limit: u32,
) -> Result<Vec<Contact>, StoreError> {
    let typed = fold(typed.trim());
    let words: Vec<&str> = typed.split_whitespace().collect();
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {CONTACT_COLUMNS}, \
             (SELECT group_concat(address, ' ') FROM contact_emails WHERE contact_id = c.id) \
         FROM contacts c JOIN address_books b ON b.id = c.book_id \
         WHERE b.enabled = 1 AND c.kind <> 'group' \
         AND (?1 IS NULL OR b.account_id IN (SELECT value FROM json_each(?1)))"
    ))?;
    let mut rows = statement.query(params![accounts_json(accounts)])?;
    let mut found: Vec<(u8, String, Contact)> = Vec::new();
    while let Some(row) = rows.next()? {
        let addresses: Option<String> = row.get(12)?;
        let named: Vec<Option<String>> = vec![row.get(3)?, row.get(4)?, row.get(5)?];
        let parts = |text: &str| -> Vec<String> {
            fold(text)
                .split(|c: char| !c.is_alphanumeric())
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let name_parts: Vec<String> = named.iter().flatten().flat_map(|text| parts(text)).collect();
        let mut all_parts = name_parts.clone();
        all_parts.extend(addresses.as_deref().map(parts).unwrap_or_default());
        let starts = |parts: &[String]| words.iter().all(|word| parts.iter().any(|part| part.starts_with(word)));
        let fit = if words.is_empty() || starts(&name_parts) {
            0
        } else if starts(&all_parts) {
            1
        } else {
            continue;
        };
        let contact = contact_of(conn, row)?;
        let sort = fold(contact.name.as_deref().unwrap_or_default());
        found.push((fit, sort, contact));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then(a.2.id.cmp(&b.2.id)));
    found.truncate(limit as usize);
    Ok(found.into_iter().map(|(_, _, contact)| contact).collect())
}

/// A photo for each of `addresses` that has one, from books in use of
/// `accounts` or every account: (address, media type, bytes).
/// Which of `addresses` belong to a contact in a book in use (not a group),
/// lower-cased; of `accounts` only, or every account's.
pub fn known(conn: &Connection, addresses: &[String], accounts: Option<&[String]>) -> Result<Vec<String>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT 1 FROM contact_emails e \
         JOIN contacts c ON c.id = e.contact_id JOIN address_books b ON b.id = c.book_id \
         WHERE e.address = lower(trim(?1)) AND b.enabled = 1 AND c.kind <> 'group' \
         AND (?2 IS NULL OR b.account_id IN (SELECT value FROM json_each(?2))) \
         LIMIT 1",
    )?;
    let accounts = accounts_json(accounts);
    let mut found = Vec::new();
    for address in addresses {
        if statement.exists(params![address, accounts])? {
            found.push(address.trim().to_lowercase());
        }
    }
    Ok(found)
}

pub fn photos(
    conn: &Connection,
    addresses: &[String],
    accounts: Option<&[String]>,
) -> Result<Vec<(String, String, Vec<u8>)>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT c.photo_type, c.photo FROM contact_emails e \
         JOIN contacts c ON c.id = e.contact_id JOIN address_books b ON b.id = c.book_id \
         WHERE e.address = lower(trim(?1)) AND b.enabled = 1 AND c.photo IS NOT NULL \
         AND (?2 IS NULL OR b.account_id IN (SELECT value FROM json_each(?2))) \
         ORDER BY e.position, c.id LIMIT 1",
    )?;
    let accounts = accounts_json(accounts);
    let mut found = Vec::new();
    for address in addresses {
        let photo = statement
            .query_row(params![address, accounts], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .optional()?;
        if let Some((media_type, bytes)) = photo {
            found.push((address.trim().to_lowercase(), media_type, bytes));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;
    use crate::accounts::{self, AuthKind, NewAccount, Security, Server};
    use regards_core::paths::DataDirs;
    use regards_core::vcard;

    async fn store() -> (tempfile::TempDir, Store) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        store
            .write(|tx| {
                for (id, email) in [("a1", "me@example.org"), ("a2", "me@work.example")] {
                    let server = Server {
                        host: "h".into(),
                        port: 993,
                        security: Security::Tls,
                    };
                    accounts::insert(
                        tx,
                        NewAccount {
                            id: id.into(),
                            display_name: "Me".into(),
                            email: email.into(),
                            auth_kind: AuthKind::Password,
                            username: "me".into(),
                            secret_key: format!("{id}/k"),
                            imap: server.clone(),
                            smtp: server,
                            imap_capabilities: vec![],
                        },
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();
        (temp, store)
    }

    fn card(text: &str) -> (String, Card) {
        let raw = format!("BEGIN:VCARD\r\nVERSION:3.0\r\n{text}\r\nEND:VCARD\r\n");
        let card = vcard::parse(raw.as_bytes()).remove(0);
        (raw, card)
    }

    #[tokio::test]
    async fn an_imported_file_is_a_book_of_its_own_that_outlives_the_server() {
        let (_temp, store) = store().await;
        let (lena_raw, lena) = card("UID:lena\r\nFN:Lena Okafor\r\nEMAIL:lena@example.net");
        let (sam_raw, sam) = card("UID:sam\r\nFN:Sam Rivera\r\nEMAIL:sam@example.net");
        let cards = vec![
            ("uid:lena".to_owned(), lena_raw.clone(), lena.clone()),
            ("uid:sam".to_owned(), sam_raw, sam),
        ];
        store
            .write(move |tx| {
                set_source(tx, "a1", "https://dav.example.org/", None, "me", false, 10)?;
                set_books(tx, "a1", &[("https://dav.example.org/ab/".into(), None)], |_| false)?;
                import_book(tx, "a1", "contacts.vcf", &cards, 20)?;
                // The server's books found again leave the file's alone.
                set_books(tx, "a1", &[("https://dav.example.org/ab/".into(), None)], |_| false)?;
                use_books(tx, "a1", &[])?;
                Ok(())
            })
            .await
            .unwrap();
        let (server, files) = store
            .read(|conn| Ok((books(conn, "a1")?, imported(conn)?)))
            .await
            .unwrap();
        assert_eq!(server.len(), 1, "a server's books leave the file's out");
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(
            (
                file.url.as_str(),
                file.name.as_deref(),
                file.enabled,
                file.count,
                file.imported_at
            ),
            ("file:contacts.vcf", Some("contacts.vcf"), true, 2, Some(20)),
            "still used when the server's books are not"
        );
        let found = store.read(|conn| lookup(conn, "sam@example.net", None)).await.unwrap();
        assert_eq!(found[0].book.as_deref(), Some("contacts.vcf"));

        // The same file again replaces it; the server disconnected leaves it.
        let again = vec![("uid:lena".to_owned(), lena_raw, lena)];
        store
            .write(move |tx| {
                import_book(tx, "a1", "contacts.vcf", &again, 30)?;
                remove_source(tx, "a1")?;
                Ok(())
            })
            .await
            .unwrap();
        let files = store.read(imported).await.unwrap();
        assert_eq!((files.len(), files[0].count, files[0].imported_at), (1, 1, Some(30)));
        assert!(
            store
                .read(|conn| lookup(conn, "sam@example.net", None))
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store
                .read(|conn| lookup(conn, "lena@example.net", None))
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(store.read(|conn| books(conn, "a1")).await.unwrap().is_empty());

        // Only an imported book is removed so; then its cards are gone.
        let (server_url, file_url) = ("https://dav.example.org/ab/".to_owned(), import_url("contacts.vcf"));
        let removed = store
            .write(move |tx| {
                Ok((
                    remove_import(tx, "a1", &server_url)?,
                    remove_import(tx, "a1", &file_url)?,
                ))
            })
            .await
            .unwrap()
            .value;
        assert_eq!(removed, (false, true));
        assert!(store.read(imported).await.unwrap().is_empty());
        assert!(
            store
                .read(|conn| lookup(conn, "lena@example.net", None))
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_server_its_books_and_their_cards() {
        let (_temp, store) = store().await;
        let books = store
            .write(|tx| {
                set_source(tx, "a1", "https://dav.example.org/", None, "me", false, 10)?;
                set_books(
                    tx,
                    "a1",
                    &[
                        ("https://dav.example.org/ab/me/contacts/".into(), Some("Contacts".into())),
                        ("https://dav.example.org/ab/me/z-server-generated--system/".into(), None),
                    ],
                    |url| url.contains("z-server-generated--"),
                )?;
                let books = books(tx, "a1")?;
                let (raw, lena) = card("FN:Lena Okafor\r\nORG:Garden Club\r\nEMAIL;TYPE=work:Lena@Example.net\r\nEMAIL:lena@home.example\r\nTEL;TYPE=cell:+41 22 000 00 00\r\nADR;TYPE=home:;;Rue du Jardin 3;Genève;;1201;Switzerland\r\nCATEGORIES:Friends");
                put(tx, books[0].id, "/ab/me/contacts/lena.vcf", Some("e1"), &raw, &lena, None)?;
                let (raw, group) = card("FN:Club\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nEMAIL:club@example.net");
                put(tx, books[0].id, "/ab/me/contacts/club.vcf", Some("e2"), &raw, &group, None)?;
                Ok(books)
            })
            .await
            .unwrap()
            .value;
        assert_eq!(
            books.iter().map(|book| book.enabled).collect::<Vec<_>>(),
            [true, false],
            "the server's own book is not used at first"
        );
        let found = store
            .read(|conn| lookup(conn, " LENA@example.net", None))
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        let lena = &found[0];
        assert_eq!(
            (lena.name.as_deref(), lena.organization.as_deref(), lena.book.as_deref()),
            (Some("Lena Okafor"), Some("Garden Club"), Some("Contacts"))
        );
        assert_eq!(lena.emails[0].value, "lena@example.net", "lower case");
        assert_eq!(lena.emails[0].label.as_deref(), Some("work"));
        assert_eq!(lena.phones[0].label.as_deref(), Some("cell"));
        assert_eq!(
            (lena.addresses[0].value.as_str(), lena.addresses[0].label.as_deref()),
            ("Rue du Jardin 3, 1201 Genève, Switzerland", Some("home"))
        );
        assert_eq!(lena.categories, ["Friends"]);
        assert!(!lena.has_photo);
        assert!(
            store
                .read(|conn| lookup(conn, "club@example.net", None))
                .await
                .unwrap()
                .is_empty(),
            "a group is no person"
        );
        assert_eq!(store.read(|conn| super::books(conn, "a1")).await.unwrap()[0].count, 1);
        assert_eq!(
            store
                .read(|conn| lookup(conn, "lena@example.net", Some(&["a2".to_owned()])))
                .await
                .unwrap(),
            [],
            "only the books of the accounts asked for"
        );

        // A card changed, one removed, and a book no longer used.
        store
            .write(move |tx| {
                let (raw, lena) = card("FN:Lena O.\r\nEMAIL:lena@example.net");
                put(
                    tx,
                    books[0].id,
                    "/ab/me/contacts/lena.vcf",
                    Some("e3"),
                    &raw,
                    &lena,
                    None,
                )?;
                assert_eq!(etags(tx, books[0].id)?.len(), 2);
                assert_eq!(remove(tx, books[0].id, &["/ab/me/contacts/club.vcf".into()])?, 1);
                Ok(())
            })
            .await
            .unwrap();
        let found = store.read(|conn| lookup(conn, "lena@example.net", None)).await.unwrap();
        assert_eq!((found[0].name.as_deref(), found[0].emails.len()), (Some("Lena O."), 1));
        assert!(
            store
                .read(|conn| lookup(conn, "lena@home.example", None))
                .await
                .unwrap()
                .is_empty()
        );
        store.write(|tx| use_books(tx, "a1", &[])).await.unwrap();
        assert!(
            store
                .read(|conn| lookup(conn, "lena@example.net", None))
                .await
                .unwrap()
                .is_empty()
        );

        // Removing the account removes its server and all.
        store.write(|tx| accounts::delete(tx, "a1").map(|_| ())).await.unwrap();
        assert_eq!(store.read(sources).await.unwrap(), []);
        let left: i64 = store
            .read(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM contacts", [], |row| row.get(0))?))
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn search_by_name_organization_or_address_and_photos() {
        let (_temp, store) = store().await;
        store
            .write(|tx| {
                set_source(tx, "a1", "https://dav.example.org/", None, "me", true, 10)?;
                set_books(tx, "a1", &[("https://dav.example.org/ab/".into(), None)], |_| false)?;
                let book = books(tx, "a1")?[0].id;
                let (raw, one) = card("FN:Zoë Martin\r\nORG:Atelier Nord\r\nEMAIL:zoe@nord.example");
                put(
                    tx,
                    book,
                    "/ab/1.vcf",
                    None,
                    &raw,
                    &one,
                    Some(("image/png", b"\x89PNGrest")),
                )?;
                let (raw, two) = card("FN:Sam Rivera\r\nEMAIL:sam@martinez.example");
                put(tx, book, "/ab/2.vcf", None, &raw, &two, None)?;
                note_pass(tx, "a1", 20, Some("the server did not answer"), false)?;
                Ok(())
            })
            .await
            .unwrap();
        let names = |typed: &'static str| {
            let store = store.clone();
            async move {
                store
                    .read(move |conn| search(conn, typed, None, 10))
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|contact| contact.name.unwrap())
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(names("zoe").await, ["Zoë Martin"], "accents aside");
        assert_eq!(names("atelier").await, ["Zoë Martin"]);
        assert_eq!(
            names("mart").await,
            ["Zoë Martin", "Sam Rivera"],
            "names before addresses"
        );
        assert_eq!(names("").await, ["Sam Rivera", "Zoë Martin"]);
        assert!(names("nobody").await.is_empty());
        let photos = store
            .read(|conn| photos(conn, &["ZOE@nord.example".into(), "sam@martinez.example".into()], None))
            .await
            .unwrap();
        assert_eq!(
            photos,
            [("zoe@nord.example".into(), "image/png".into(), b"\x89PNGrest".to_vec())]
        );
        let source = store.read(|conn| source(conn, "a1")).await.unwrap().unwrap();
        assert_eq!(
            (source.own_password, source.last_sync_at, source.last_error.as_deref()),
            (true, Some(20), Some("the server did not answer"))
        );
        // A new login forgets the error.
        store
            .write(|tx| {
                set_source(
                    tx,
                    "a1",
                    "https://dav.example.org/",
                    Some("https://dav.example.org/ab/"),
                    "me",
                    true,
                    30,
                )
            })
            .await
            .unwrap();
        let source = store.read(|conn| super::source(conn, "a1")).await.unwrap().unwrap();
        assert_eq!(
            (source.last_error, source.home_url.as_deref()),
            (None, Some("https://dav.example.org/ab/"))
        );
        assert_eq!(
            store.read(|conn| books(conn, "a1")).await.unwrap().len(),
            1,
            "books stay"
        );
    }
}
