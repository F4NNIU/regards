# ADR-0022: Contacts from the person's CardDAV server, read-only

- **Status:** Accepted (2026-12-14). §10, importing a `.vcf` file, added the same day.
- **Date:** 2026-12-14
- **Deciders:** Project owner

## Context

Regards has no address book. It suggests recipients only from the mail stored on the computer (`people`, migration 0032): who each account writes with. So someone the person has never written to from this computer is never suggested, and every name comes from message headers.

People keep their contacts on a server and sync them to their phone with CardDAV ([RFC 6352](https://www.rfc-editor.org/rfc/rfc6352)), for example with DAVx⁵ on Android. Issue #358 asked Regards to read them from there.

**Who offers CardDAV** (research of 2026-12-14):
- **With a password or an app password:**
  - iCloud (an app-specific password, always)
  - Fastmail
  - Infomaniak (`sync.infomaniak.com`; the user name is an ID such as `AB12345`, not the address)
  - mailbox.org, Posteo, Zoho, GMX, Web.de
  - every common self-hosted server: Nextcloud, ownCloud 10, Radicale, Baïkal, SOGo/mailcow, Zimbra, Synology, Stalwart, Kolab
- **Only with OAuth:** Google (its own `carddav` scope, vCard 3.0 only).
- **Not at all:**
  - Microsoft (only Microsoft Graph)
  - Proton and Tuta (only a `.vcf` export)
  - Yahoo (unmaintained)

**Other mail clients** that read CardDAV: Thunderbird (since 91, after the most-voted request in its tracker), Apple Mail, eM Client, Evolution, KMail, Mailspring, aerc.

**The privacy rule** ([ADR-0015](0015-privacy-telemetry-and-ai.md)) already allows the free app to reach "the user's mail, contact and calendar providers". The agent rule ([ADR-0012](0012-agent-gateway.md)) already lists contacts among what the Read level may read.

## Decision

### 1. Scope: read-only CardDAV

- Regards reads contacts from the person's CardDAV server, read-only: it never creates, changes or deletes a card there.
- The contacts serve three places:
  - recipient suggestions, as one types;
  - the sender card, with the contact's name, photo, organization, phones and other addresses;
  - the agent tools, at the Read level.

### 2. A contacts server belongs to a mail account

- Each mail account may have one contacts server: Settings › Accounts › the account › Contacts. The person ticks the address books to use.
- Contacts belong to the person, so in the app every connected address book serves every account.
- An agent sees only the address books of accounts open to it at Read, as with mail.
- Removing the account removes its contacts and their password.

### 3. Connecting

- **Where the server is**, tried in this order:
  1. the address the person typed, if any;
  2. the providers we know (`sync.infomaniak.com`, iCloud, Fastmail…);
  3. `https://<domain>/.well-known/carddav`;
  4. the `_carddavs._tcp` SRV record and its `path` TXT record (RFC 6764), looked up on the computer as for mail.
  - What 3 and 4 name gets the login by itself only on the address's own domain, or when it is the account's mail server. Elsewhere, the person is shown its name and agrees first: DNS is not signed, so anyone on the network could name a server of theirs (RFC 6764 §8).

  No lookup service is asked: the rule of the sign-up redesign holds here too.
- **The login:**
  - The user name starts as the mail account's.
  - The password is the account's mail password, or its own password, kept in the vault under `<account>/contacts-password`. That one goes only to the server it was given for: another server, or a new search, asks for it again.
  - An OAuth account always needs a password of its own.
- **Finding the address books:** `current-user-principal` (RFC 5397), then `addressbook-home-set`, then the books in it. A server without a principal (Synology) gets the typed address used as the home, and an address book typed directly is used as it is.
- **Books ticked at first:** all of them, except Nextcloud's generated system books (`z-server-generated--…`, `z-app-generated--…`), which can hold every user of the server.

### 4. Syncing

- **When:**
  - 30 seconds after the daemon starts, then every 30 minutes;
  - at once after connecting, and on "Sync now".
- **Checking for changes:** first, one `PROPFIND` (Depth 0) per book. If the server can tell changes (`supported-report-set` lists `sync-collection`), Regards asks for them with the token it kept (RFC 6578). Otherwise, if the `getctag` is unchanged, there is nothing to do; else it lists every card's ETag and compares.
- **When the server refuses the token** (400, 403, 409, 410, 412 or `valid-sync-token`): Regards forgets the token and lists everything once. Regards remembers when a server never offered `sync-collection`, so a refusal does not repeat on every pass.
- **A long answer cut short** (507): Regards asks again with the new token.
- **Fetching cards:** changed cards come in `addressbook-multiget` batches of 50; a batch's answer may be up to 32 MiB.
- **The token** moves forward only once its cards are stored.
- **Cards the server no longer lists** are removed.
- **A refused password (401) stops that server's sync** until the person enters the password again. Some servers lock out an address after repeated failures. A 403 or a 5xx is shown and tried again at the next pass.

### 5. HTTP

- **Requests:** `PROPFIND` and `REPORT` go through `regards-net`'s own HTTPS client, extended with methods, request headers, response headers and a size cap per request. As for mail, there is never an invalid certificate and never plain HTTP, except to this computer.
- **Authentication:** Basic first. Digest (RFC 7616, MD5 or SHA-256) when the server asks for it, as Baïkal does by default.
- **Redirects:**
  - Regards follows at most 5, keeping the method;
  - never to `http://`;
  - credentials go only to the same site: the same host, or hosts under the same parent domain (`contacts.icloud.com` → `p42-contacts.icloud.com`).
- **Hrefs** in answers are resolved against the request's address, and one on another site is ignored.

### 6. Cards

- **The parser:** our own, in `regards-core::vcard`. It reads vCard 2.1, 3.0 and 4.0, leniently:
  - folds that cut a character;
  - bare line feeds;
  - quoted-printable and charsets;
  - Apple's `itemN.X-ABLabel` labels;
  - both group styles: `KIND:group`, and `X-ADDRESSBOOKSERVER-KIND`.
- **What is stored, per card:**
  - its href, ETag and UID;
  - the card as the server sent it, so a better parser can read it again without downloading it;
  - what Regards shows.
- **The name:** `FN`, or the organization for Apple's company cards (`X-ABShowAs:COMPANY`), else `N`, else the organization. An `FN` that is only the address counts as no name.
- **Photos:**
  - A photo in the card is kept if it is a JPEG, PNG, GIF or WebP of at most 512 KiB. SVG is never kept: it can hold scripts.
  - A photo given as a link is fetched by the daemon at sync time only on the address book's own site, with its credentials (iCloud's photos need them), under the same limits. Any other link is never fetched: a third party would learn when the card is looked at.
  - The app never receives a photo's address, only its bytes.
- **Group cards** are stored but never suggested as a person.

### 7. Suggestions

- **Every address of a card** is suggested, not only the first.
- **A contact adds a name and a boost; it does not outrank everyone.**
  - Each of its addresses counts as much as one message received today.
  - It adds to what the mail already counts, so someone written to often still comes first.
  - The no-reply filter does not apply to an address the person saved.
- **Names:** the contact's name wins over the name in message headers.
- **"Don't suggest"** covers contacts too.
- **Blocked senders** stay out.

### 8. Protocol

| Method | Who | What |
| --- | --- | --- |
| `contacts.discover` | app | Find the server and its address books for an account and a login, without saving |
| `contacts.connect` | app | Save the server, login and ticked books, then sync |
| `contacts.set_books` | app | Change which books are used |
| `contacts.refresh_books` | app | Ask the server for its books again: new ones listed and not used, gone ones removed |
| `contacts.disconnect` | app | Forget the server, its contacts and its password |
| `contacts.sync` | app | Sync now |
| `contacts.status` | app | Each account's server: books, counts, last sync, last error |
| `contacts.lookup` | Read | The contacts that have an address |
| `contacts.search` | Read | Contacts by name, organization or address |
| `contacts.photos` | app | Photos for addresses, as bytes, for avatars; with `known`, the addresses among them that are in the contacts at all, so the list can grey the strangers |
| `contacts.import` | app | Import a `.vcf` file the person chose as one of the account's books (§10) |
| `contacts.remove_import` | app | Remove an imported book and its contacts |

- `people.suggest` takes contacts into account by itself, with no new parameter. Each suggestion says whether it is a contact, and from which book and organization, so the composer can group them.
- The CLI and MCP gain a `contacts` tool (search and lookup) at the Read level.

### 9. Order of work

Small pull requests, each one green on its own:
1. This ADR and the vCard parser.
2. HTTP methods, headers, redirects and Digest in `regards-net`; WebDAV XML (requests and multistatus) in `regards-core`.
3. Storage (migration 0052), and contacts in `people.suggest`.
4. The daemon: discovery, sync, protocol, CLI tool, and tests against a fake CardDAV server.
5. The app: Settings, sender card, avatars, French and Chinese, the website.
6. A live test against a real server, Radicale, in the CI job that runs the live IMAP tests: discovery, a wrong password, sync, then another client's changes followed with the server's own sync token.

### 10. Importing a `.vcf` file

For people whose provider has no contacts server Regards can use: Google, Microsoft, Proton and Tuta all export `.vcf` files.
- **An imported file is an address book of its account**, like a server's. So lookups, suggestions, photos and agents' access work for it unchanged. It is always used, never synced, and it stays when the server is disconnected.
- **Its address is `file:` and the file's name.** Importing a file of the same name again replaces its cards, which is how it is brought up to date.
- **Picking the file:** the app opens the system's file dialog, and the daemon reads the file, as for attachments. The WebView never sees a path.
- **What is kept:** cards with a name or an address. Files are read up to 64 MB, as UTF-8 or UTF-16, and cards up to 1 MB. Photos in the file are kept; photos it only links to are not fetched.
- **Storage:** migration 0053 lets a book exist without a server (`imported_at`). Rebuilding the table clears the cards already synced, so they are fetched again.
- **Protocol:** `contacts.import` and `contacts.remove_import`, both for the app only. `contacts.status` also lists the imported books.

## Alternatives considered

- **libdav (ISC), the Rust library under pimsync.** It handles discovery and sync well. Against it:
  - it brings hyper, tower, a second XML parser and a second DNS stack;
  - its SRV lookup reads `/etc/resolv.conf`, so it fails on Windows;
  - it has neither Digest nor vCard parsing.
- **calcard (Apache-2.0 OR MIT), Stalwart's vCard and iCalendar parser.** Complete and lenient, but about 39,000 lines, mostly calendars, and it pulls in chrono and chrono-tz. Reading contacts needs about 700 lines.
- **Microsoft Graph and the Google People API.** They reach Microsoft users and Google's "other contacts", but each needs a new scope, and Google needs a new verification. Left for later; CardDAV reaches the most people first.
- **JMAP Contacts (RFC 9610).** Fastmail and Stalwart offer it, but both also offer CardDAV. It makes sense only if Regards gains JMAP mail.
- **The operating system's address book.** On Windows it needs package identity and a capability; little gain.
- **Asking the server on every keystroke** (aerc's `carddav-query`). Not possible offline, and slow.
- **Contacts on their own, apart from accounts.** That needs its own access setting for agents. Tying a server to an account reuses the one that exists.
- **Writing back** (create and edit contacts). Later. It needs conflict handling with ETags (`If-Match`), and the parser keeps the raw card for that.

## Consequences

- People who keep contacts on a CardDAV server get their names, photos and addresses in Regards.
- **New network destinations:** the person's contacts server, which they choose like their mail server, and the providers in the known list. `docs/privacy.md` and the egress test list them.
- **One new crate, `md-5`** (RustCrypto), for Digest.
- **Avatars:** they show a contact's photo when there is one. Regards still never fetches a picture of a person from the open web.
- **Follow-ups:**
  - ~~importing a `.vcf` file~~: done, §10;
  - Google contacts once its OAuth scope is approved;
  - Microsoft contacts through Graph;
  - writing back;
  - CalDAV for invitations.

## References

- [RFC 6352](https://www.rfc-editor.org/rfc/rfc6352) CardDAV
- [RFC 6350](https://www.rfc-editor.org/rfc/rfc6350) vCard 4.0
- [RFC 2426](https://www.rfc-editor.org/rfc/rfc2426) vCard 3.0
- [RFC 6764](https://www.rfc-editor.org/rfc/rfc6764) service discovery
- [RFC 6578](https://www.rfc-editor.org/rfc/rfc6578) WebDAV sync
- [RFC 5397](https://www.rfc-editor.org/rfc/rfc5397) current principal
- [RFC 7616](https://www.rfc-editor.org/rfc/rfc7616) HTTP Digest
- [RFC 6868](https://www.rfc-editor.org/rfc/rfc6868) parameter escapes
- Providers: [DAVx⁵ "tested with"](https://www.davx5.com/tested-with), [Google CardDAV](https://developers.google.com/people/carddav), [Infomaniak](https://www.infomaniak.com/en/support/faq/2047)
- How other clients do it (design only, no code taken):
  - Thunderbird's `CardDAVDirectory` and `CardDAVUtils`
  - DAVx⁵'s `DavResourceFinder` and `SyncManager`, and dav4jvm
  - Evolution's CardDAV backend
  - Mailspring's `DAVWorker`
  - libdav
  - vdirsyncer
