import { type FormEvent, useCallback, useEffect, useState } from "react";
import type { AccountSummary } from "./accounts";
import { useChanges } from "./changes";
import type { ConfirmRequest } from "./Confirm";
import {
  type ContactsBook,
  type ContactsImported,
  type ContactsSource,
  type FoundBook,
  connectContacts,
  contactsStatus,
  disconnectContacts,
  discoverContacts,
  forgetPhotos,
  importContacts,
  removeImportedContacts,
  setContactBooks,
  syncContacts,
} from "./contacts";
import { SecretInput } from "./Fields";
import { appLocale, t, tn } from "./i18n";
import { serviceError } from "./i18n-daemon";
import { Choice, Toggle } from "./SettingsControls";

/** A book's name, or the last part of its address. */
const bookName = (book: { name?: string; url: string }) =>
  book.name?.trim() || decodeURIComponent(book.url.replace(/\/+$/, "").split("/").pop() ?? book.url);

/**
 * An account's contacts (Settings › Accounts › Details, ADR-0022): connect
 * its server, choose which of its address books to use, see when it last
 * synced; and import `.vcf` files. Read-only: Regards never changes the
 * contacts.
 */
export function AccountContacts({
  account,
  confirm,
}: {
  account: AccountSummary;
  confirm: (request: ConfirmRequest) => Promise<boolean>;
}) {
  // undefined: not read yet; null: no server.
  const [source, setSource] = useState<ContactsSource | null | undefined>(undefined);
  const [imported, setImported] = useState<ContactsImported[]>([]);
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const read = useCallback(() => {
    contactsStatus().then(
      ({ sources, imported }) => {
        setSource(sources.find((one) => one.account_id === account.id) ?? null);
        setImported(imported.filter((one) => one.account_id === account.id));
      },
      (failure: unknown) => setError(String(failure)),
    );
  }, [account.id]);
  useEffect(read, [read]);
  useChanges(read);
  // A sync that ended may have brought photos.
  const synced = source?.last_sync_at;
  useEffect(() => {
    if (synced) forgetPhotos();
  }, [synced]);

  const act = async (run: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await run();
      read();
    } catch (failure) {
      setError(String(failure));
    } finally {
      setBusy(false);
    }
  };
  const disconnect = async () => {
    const ok = await confirm({
      title: t("Disconnect the contacts of {account}?", { account: account.email }),
      body: t("Its contacts are removed from this computer, with the password kept for the server. Nothing changes on the server."),
      confirm: t("Disconnect"),
      danger: true,
    });
    if (ok) await act(() => disconnectContacts(account.id));
  };
  const chooseBook = (book: ContactsBook, used: boolean) => {
    if (!source) return;
    const books = source.books.filter((one) => (one.url === book.url ? used : one.used)).map((one) => one.url);
    void act(() => setContactBooks(account.id, books));
  };

  if (source === undefined) return null;
  return (
    <section className="account-contacts" aria-label={t("Contacts")}>
      <h4 className="settings-subhead">{t("Contacts")}</h4>
      {editing ? (
        <ConnectForm
          account={account}
          source={source}
          onCancel={() => setEditing(false)}
          onDone={() => {
            setEditing(false);
            read();
          }}
        />
      ) : source === null ? (
        <>
          <p className="muted small">
            {t("Show the people in your address book as you write, on their cards and with their photos, from your contacts server (CardDAV: iCloud, Fastmail, Infomaniak, Nextcloud…). Read-only: Regards never changes them.")}
          </p>
          {error && <p className="error small" role="alert">{serviceError(error)}</p>}
          <div className="login-buttons">
            <button type="button" className="btn small" onClick={() => setEditing(true)}>
              {t("Connect contacts…")}
            </button>
          </div>
        </>
      ) : (
        <>
          <dl className="login-facts">
            <dt>{t("Server")}</dt>
            <dd>{source.url}</dd>
            <dt>{t("User name")}</dt>
            <dd>{source.username}</dd>
            <dt>{t("Password")}</dt>
            <dd>{source.own_password ? t("Its own") : t("The mail password")}</dd>
          </dl>
          <ul className="contacts-books" aria-label={t("Address books")}>
            {source.books.map((book) => (
              <li key={book.url}>
                <span className="contacts-book">
                  <strong>{bookName(book)}</strong>
                  <span className="muted small">
                    {book.used ? tn(book.count, "1 contact", "{count} contacts") : t("Not used")}
                  </span>
                </span>
                <Toggle
                  label={t("Use {book}", { book: bookName(book) })}
                  on={book.used}
                  onChange={(on) => chooseBook(book, on)}
                />
              </li>
            ))}
          </ul>
          <p
            aria-live="polite"
            className={error || source.last_error || source.needs_password ? "small error" : "small muted"}
          >
            {error
              ? serviceError(error)
              : source.syncing
                ? t("Syncing…")
                : source.needs_password
                  ? t("The server refused the password: enter it again.")
                  : source.last_error
                    ? t("Sync failed: {problem}", { problem: serviceError(source.last_error) })
                    : source.last_sync_at
                      ? t("Synced at {time}", { time: syncedAt(source.last_sync_at) })
                      : t("Not synced yet")}
          </p>
          <div className="login-buttons">
            <button type="button" className="btn small" onClick={() => setEditing(true)}>
              {source.needs_password ? t("Enter the password…") : t("Change sign-in…")}
            </button>
            <button
              type="button"
              className="btn small"
              onClick={() => void act(() => syncContacts(account.id))}
              disabled={busy || source.syncing || source.needs_password}
            >
              {t("Sync now")}
            </button>
            <button type="button" className="btn small" onClick={() => void disconnect()} disabled={busy}>
              {t("Disconnect…")}
            </button>
          </div>
        </>
      )}
      {!editing && <ImportedFiles account={account} books={imported} confirm={confirm} onChange={read} />}
    </section>
  );
}

/** The day a file was imported. */
const importedOn = (ms: number) =>
  new Date(ms).toLocaleDateString(appLocale(), { day: "numeric", month: "short", year: "numeric" });

/**
 * Books imported from `.vcf` files: contacts with no server to sync them,
 * such as those exported from Google Contacts, Outlook or a phone. Each is
 * used until removed; the same file imported again replaces it.
 */
function ImportedFiles({
  account,
  books,
  confirm,
  onChange,
}: {
  account: AccountSummary;
  books: ContactsImported[];
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  onChange: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const act = async (run: () => Promise<string | null>) => {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      setNotice(await run());
      onChange();
    } catch (failure) {
      setError(String(failure));
    } finally {
      setBusy(false);
    }
  };
  const importFile = () =>
    act(async () => {
      const result = await importContacts(account.id);
      if (!result) return null;
      const file = bookName(result.book);
      const done = tn(result.book.count, "1 contact imported from {file}.", "{count} contacts imported from {file}.", { file });
      if (result.skipped === 0) return done;
      const left = tn(
        result.skipped,
        "1 card was left out: unreadable, or with neither a name nor an address.",
        "{count} cards were left out: unreadable, or with neither a name nor an address.",
      );
      return `${done} ${left}`;
    });
  const remove = async (book: ContactsImported) => {
    const ok = await confirm({
      title: t("Remove {file}?", { file: bookName(book) }),
      body: t("Its contacts are removed from this computer. The file itself is not touched."),
      confirm: t("Remove"),
      danger: true,
    });
    if (ok) await act(() => removeImportedContacts(account.id, book.url).then(() => null));
  };
  return (
    <div className="contacts-files">
      {books.length > 0 ? (
        <ul className="contacts-books" aria-label={t("Imported files")}>
          {books.map((book) => (
            <li key={book.url}>
              <span className="contacts-book">
                <strong>{bookName(book)}</strong>
                <span className="muted small">
                  {tn(book.count, "1 contact", "{count} contacts")} ·{" "}
                  {t("imported on {date}", { date: importedOn(book.imported_at) })}
                </span>
              </span>
              <button type="button" className="btn small" onClick={() => void remove(book)} disabled={busy}>
                {t("Remove…")}
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted small">
          {t("Contacts in a .vcf file, exported from Google Contacts, Outlook or a phone, can be imported too. Import the file again to bring it up to date.")}
        </p>
      )}
      {(error || notice) && (
        <p aria-live="polite" className={error ? "small error" : "small muted"}>
          {error ? serviceError(error) : notice}
        </p>
      )}
      <div className="login-buttons">
        <button type="button" className="btn small" onClick={() => void importFile()} disabled={busy}>
          {t("Import a .vcf file…")}
        </button>
      </div>
    </div>
  );
}

/**
 * Where the server is and how to sign in to it, then which of its books to
 * use. Empty, the address is looked for from the account's: its provider,
 * then its domain.
 */
function ConnectForm({
  account,
  source,
  onCancel,
  onDone,
}: {
  account: AccountSummary;
  source: ContactsSource | null;
  onCancel: () => void;
  onDone: () => void;
}) {
  // Microsoft and Google accounts have no mail password to lend.
  const oauth = Boolean(account.sign_in && account.sign_in !== "password");
  const accountUser = account.username || account.email;
  const [url, setUrl] = useState(source?.url ?? "");
  const [username, setUsername] = useState(source && source.username !== accountUser ? source.username : "");
  const [which, setWhich] = useState<"mail" | "own">(oauth || source?.own_password ? "own" : "mail");
  const [password, setPassword] = useState("");
  const [found, setFound] = useState<{ url: string; books: FoundBook[] } | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [busy, setBusy] = useState<"finding" | "connecting" | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Its own password: a new one typed, else the one kept (when there is one).
  const needsPassword = which === "own" && !password && !source?.own_password;
  const login = (at: string) => ({
    accountId: account.id,
    url: at,
    username,
    password: which === "own" && password ? password : null,
    mailPassword: which === "mail",
  });

  const find = async (event: FormEvent) => {
    event.preventDefault();
    setBusy("finding");
    setError(null);
    try {
      const result = await discoverContacts(login(url));
      setFound(result);
      setChosen(result.books.filter((book) => book.suggested).map((book) => book.url));
    } catch (failure) {
      setError(String(failure));
    } finally {
      setBusy(null);
    }
  };
  const connect = async () => {
    if (!found) return;
    setBusy("connecting");
    setError(null);
    try {
      await connectContacts(login(found.url), chosen);
      onDone();
    } catch (failure) {
      setError(String(failure));
      setBusy(null);
    }
  };

  if (found) {
    return (
      <div className="account-form login-form">
        <p className="small muted">{t("Found at {url}. Choose the address books to use:", { url: found.url })}</p>
        <ul className="contacts-books" aria-label={t("Address books")}>
          {found.books.map((book) => (
            <li key={book.url}>
              <span className="contacts-book">
                <strong>{bookName(book)}</strong>
                {!book.suggested && <span className="muted small">{t("Made by the server")}</span>}
              </span>
              <Toggle
                label={t("Use {book}", { book: bookName(book) })}
                on={chosen.includes(book.url)}
                onChange={(on) =>
                  setChosen((now) => (on ? [...now, book.url] : now.filter((one) => one !== book.url)))
                }
              />
            </li>
          ))}
        </ul>
        <p aria-live="polite" className={error ? "form-status error" : "form-status"}>
          {busy === "connecting" ? t("Connecting…") : serviceError(error)}
        </p>
        <div className="dialog-actions">
          <button type="button" className="btn small" onClick={() => setFound(null)} disabled={busy !== null}>
            {t("Back")}
          </button>
          <button
            type="button"
            className="btn small primary"
            onClick={() => void connect()}
            disabled={busy !== null || chosen.length === 0}
          >
            {t("Connect")}
          </button>
        </div>
      </div>
    );
  }

  return (
    <form className="account-form login-form" onSubmit={find}>
      <label>
        {t("Server address")}
        <input
          className="input"
          value={url}
          onChange={(event) => setUrl(event.target.value)}
          placeholder={t("Looked for from {address} when empty", { address: account.email })}
          autoComplete="url"
          spellCheck={false}
        />
        <span className="muted small">{t("Such as sync.infomaniak.com, or your Nextcloud's address.")}</span>
      </label>
      <label>
        {t("User name, if it is not {user}", { user: accountUser })}
        <input
          className="input"
          value={username}
          onChange={(event) => setUsername(event.target.value)}
          autoComplete="username"
          spellCheck={false}
        />
      </label>
      {!oauth && (
        <Choice
          label={t("Password")}
          value={which}
          options={[
            { id: "mail", label: t("The mail password") },
            { id: "own", label: t("Another password") },
          ]}
          onChange={setWhich}
        />
      )}
      {which === "own" && (
        <label>
          {t("Password")}
          <SecretInput
            value={password}
            onChange={setPassword}
            placeholder={source?.own_password ? t("Leave empty to keep the saved one") : undefined}
            autoComplete="current-password"
          />
          <span className="muted small">{t("iCloud needs an app-specific password, made at account.apple.com.")}</span>
        </label>
      )}
      <p aria-live="polite" className={error ? "form-status error" : "form-status"}>
        {busy === "finding" ? t("Looking for the address books…") : serviceError(error)}
      </p>
      <div className="dialog-actions">
        <button type="button" className="btn small" onClick={onCancel} disabled={busy !== null}>
          {t("Cancel")}
        </button>
        <button type="submit" className="btn small primary" disabled={busy !== null || needsPassword}>
          {t("Find address books")}
        </button>
      </div>
    </form>
  );
}

/** When it last synced: the time today, else the day and the time. */
function syncedAt(ms: number): string {
  const date = new Date(ms);
  const clock = { hour: "2-digit", minute: "2-digit" } as const;
  return date.toDateString() === new Date().toDateString()
    ? date.toLocaleTimeString(appLocale(), clock)
    : date.toLocaleString(appLocale(), { day: "numeric", month: "short", ...clock });
}
