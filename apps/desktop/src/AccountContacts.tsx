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
  refreshContactBooks,
  setContactBooks,
  syncContacts,
} from "./contacts";
import { SecretInput } from "./Fields";
import { listDate } from "./format";
import { appLocale, t, tn } from "./i18n";
import { serviceError } from "./i18n-daemon";
import { Icon } from "./icons";
import { Menu, type MenuRequest, anchorOf } from "./Menu";
import { Choice } from "./SettingsControls";

/** A book's name, or the last part of its address. */
const bookName = (book: { name?: string; url: string }) =>
  book.name?.trim() || decodeURIComponent(book.url.replace(/\/+$/, "").split("/").pop() ?? book.url);

/** A server by its host: `dav.example.org`, not the whole address. */
const hostOf = (url: string) => {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
};

/** The server in an address as typed, `https://` or not: its host and port. */
const serverOf = (address: string) => hostOf(address.includes("://") ? address : `https://${address}`);

/** The domain of a mail address. */
const domainOf = (address: string) => address.slice(address.lastIndexOf("@") + 1);

/** How many contacts a source's used books hold together. */
const countOf = (source: ContactsSource) => source.books.reduce((sum, book) => (book.used ? sum + book.count : sum), 0);

/**
 * An account's contacts (Settings › Accounts › Details, ADR-0022): the
 * contacts server as a card, with its address books; the `.vcf` files
 * imported, each a card; and one button to add more. Read-only: Regards
 * never changes the contacts.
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
  const [connecting, setConnecting] = useState(false);
  const [details, setDetails] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [menu, setMenu] = useState<MenuRequest | null>(null);
  const [toast, setToast] = useState<string | null>(null);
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
  // What an import did goes away by itself.
  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => setToast(null), 10_000);
    return () => clearTimeout(timer);
  }, [toast]);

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
  const sync = () => void act(() => syncContacts(account.id));
  /** Ask the server for its books again, and show the list. */
  const refreshBooks = async () => {
    await act(() => refreshContactBooks(account.id));
    setDetails(true);
    setToast(t("The list of books is up to date."));
  };
  const disconnect = async () => {
    if (!source) return;
    const ok = await confirm({
      title: t("Disconnect {host}?", { host: hostOf(source.url) }),
      body: tn(
        countOf(source),
        "Its 1 contact leaves Regards; nothing changes on the server. Imported files stay. Your mail, notes and sender rules are kept.",
        "Its {count} contacts leave Regards; nothing changes on the server. Imported files stay. Your mail, notes and sender rules are kept.",
      ),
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
  /** Pick a file and import it; `again` for one already imported, asked first. */
  const importFile = async (again?: ContactsImported) => {
    if (again) {
      const ok = await confirm({
        title: t("Replace the contacts from {file}?", { file: bookName(again) }),
        body: tn(
          again.count,
          "Choose the file again, exported anew: its contacts replace the 1 here. A file with another name is added beside it.",
          "Choose the file again, exported anew: its contacts replace the {count} here. A file with another name is added beside it.",
        ),
        confirm: t("Choose the file…"),
      });
      if (!ok) return;
    }
    await act(async () => {
      const result = await importContacts(account.id);
      if (!result) return;
      const file = bookName(result.book);
      const done = tn(result.book.count, "1 contact imported from {file}.", "{count} contacts imported from {file}.", { file });
      const left =
        result.skipped === 0
          ? ""
          : tn(result.skipped, "1 card left out: no name and no address.", "{count} cards left out: no name and no address.");
      setToast(`${done} ${left}`.trim());
    });
  };
  const removeFile = async (book: ContactsImported) => {
    const ok = await confirm({
      title: t("Remove {file}?", { file: bookName(book) }),
      body: tn(
        book.count,
        "Its 1 contact leaves Regards. The file on your disk is not touched.",
        "Its {count} contacts leave Regards. The file on your disk is not touched.",
      ),
      confirm: t("Remove"),
      danger: true,
    });
    if (ok) await act(() => removeImportedContacts(account.id, book.url));
  };

  const sourceMenu = (anchor: HTMLElement) =>
    setMenu({
      anchor: anchorOf(anchor, "end"),
      label: t("More actions for the contacts server"),
      entries: [
        { label: t("Sync now"), icon: "refresh", disabled: busy || source?.syncing || source?.needs_password, onSelect: sync },
        { label: t("Change sign-in…"), icon: "lock", onSelect: () => setConnecting(true) },
        { label: t("Refresh the list of books"), icon: "people", disabled: busy || source?.needs_password, onSelect: () => void refreshBooks() },
        { label: details ? t("Hide details") : t("Details"), icon: "settings", onSelect: () => setDetails(!details) },
        "separator",
        { label: t("Disconnect…"), icon: "trash", danger: true, onSelect: () => void disconnect() },
      ],
    });
  const fileMenu = (anchor: HTMLElement, book: ContactsImported) =>
    setMenu({
      anchor: anchorOf(anchor, "end"),
      label: t("More actions for {file}", { file: bookName(book) }),
      entries: [{ label: t("Remove…"), icon: "trash", danger: true, onSelect: () => void removeFile(book) }],
    });
  const addMenu = (anchor: HTMLElement) =>
    setMenu({
      anchor: anchorOf(anchor, "start"),
      label: t("Add contacts"),
      entries: [
        {
          label: t("Connect a server…"),
          icon: "people",
          disabled: source !== null,
          detail: source ? t("One per account") : undefined,
          onSelect: () => setConnecting(true),
        },
        { label: t("Import a .vcf file…"), icon: "text", onSelect: () => void importFile() },
      ],
    });

  if (source === undefined) return null;
  const nothing = source === null && imported.length === 0;
  return (
    <section className="account-contacts" aria-label={t("Contacts")}>
      <h4 className="settings-subhead">{t("Contacts")}</h4>
      {connecting ? (
        <ConnectFlow
          account={account}
          source={source}
          onCancel={() => setConnecting(false)}
          onDone={() => {
            setConnecting(false);
            read();
          }}
        />
      ) : nothing ? (
        <>
          <p className="muted small">
            {t("People from your address book as you write, on their cards and in the list, with their photos. Regards never changes them.")}
          </p>
          <div className="login-buttons">
            <button type="button" className="btn small" onClick={() => setConnecting(true)}>
              {t("Connect a server…")}
            </button>
            <button type="button" className="btn small" onClick={() => void importFile()} disabled={busy}>
              {t("Import a .vcf file…")}
            </button>
          </div>
        </>
      ) : (
        <>
          {source && (
            <div className="contacts-card" data-source="server">
              <div className="contacts-card-head">
                <span className="contacts-card-icon" aria-hidden="true">
                  <Icon name="people" size={20} />
                </span>
                <div className="contacts-card-text">
                  <strong>{hostOf(source.url)}</strong>
                  <SourceStatus source={source} />
                </div>
                <button
                  type="button"
                  className="icon-btn small"
                  title={t("Sync now")}
                  aria-label={t("Sync now")}
                  onClick={sync}
                  disabled={busy || source.syncing || source.needs_password}
                >
                  <Icon name="refresh" size={16} className={source.syncing ? "spinning" : undefined} />
                </button>
                <button
                  type="button"
                  className="icon-btn small"
                  title={t("More")}
                  aria-label={t("More actions for the contacts server")}
                  aria-haspopup="menu"
                  onClick={(event) => sourceMenu(event.currentTarget)}
                >
                  <Icon name="more" size={16} />
                </button>
              </div>
              {source.needs_password ? (
                <div className="contacts-warn" role="status">
                  <Icon name="warning" size={18} />
                  <div>
                    <strong>{t("The server refused the password.")}</strong>
                    <span>{t("Enter it again to keep the contacts in step.")}</span>
                  </div>
                  <button type="button" className="link" onClick={() => setConnecting(true)}>
                    {t("Enter it…")}
                  </button>
                </div>
              ) : (
                source.last_error && (
                  <div className="contacts-warn" role="status">
                    <Icon name="warning" size={18} />
                    <div>
                      <strong>{t("The last sync failed.")}</strong>
                      <span>{serviceError(source.last_error)}</span>
                    </div>
                    <button type="button" className="link" onClick={sync} disabled={busy || source.syncing}>
                      {t("Try now")}
                    </button>
                  </div>
                )
              )}
              {details && (
                <dl className="login-facts">
                  <dt>{t("Server")}</dt>
                  <dd>{source.url}</dd>
                  <dt>{t("User name")}</dt>
                  <dd>{source.username}</dd>
                  <dt>{t("Password")}</dt>
                  <dd>{source.own_password ? t("Its own") : t("The mail password")}</dd>
                </dl>
              )}
              <ul className="contacts-books" aria-label={t("Address books")}>
                {source.books.map((book) => (
                  <li key={book.url}>
                    <label className="contacts-check">
                      <input type="checkbox" checked={book.used} disabled={busy} onChange={(event) => chooseBook(book, event.target.checked)} />
                      <span className="contacts-book">
                        <strong>{bookName(book)}</strong>
                      </span>
                    </label>
                    <span className="muted small">{book.used ? tn(book.count, "1 contact", "{count} contacts") : t("Not used")}</span>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {imported.map((book) => (
            <div className="contacts-card" data-source="file" key={book.url}>
              <div className="contacts-card-head">
                <span className="contacts-card-icon" aria-hidden="true">
                  <Icon name="text" size={20} />
                </span>
                <div className="contacts-card-text">
                  <strong>{bookName(book)}</strong>
                  <span className="muted small">
                    {tn(book.count, "1 contact", "{count} contacts")} · {t("imported {date}", { date: importedOn(book.imported_at) })}
                  </span>
                </div>
                <button type="button" className="btn small" onClick={() => void importFile(book)} disabled={busy}>
                  {t("Import again…")}
                </button>
                <button
                  type="button"
                  className="icon-btn small"
                  title={t("More")}
                  aria-label={t("More actions for {file}", { file: bookName(book) })}
                  aria-haspopup="menu"
                  onClick={(event) => fileMenu(event.currentTarget, book)}
                >
                  <Icon name="more" size={16} />
                </button>
              </div>
            </div>
          ))}
          <p className="muted small contacts-foot">
            {t("Read-only: Regards never changes your contacts, on the server or in a file. A server is synced every 30 minutes.")}
          </p>
          <div className="login-buttons">
            <button type="button" className="btn small" aria-haspopup="menu" onClick={(event) => addMenu(event.currentTarget)}>
              {t("Add contacts")}
              <Icon name="chevronDown" size={14} />
            </button>
          </div>
        </>
      )}
      {error && (
        <p className="error small" role="alert">
          {serviceError(error)}
        </p>
      )}
      {menu && <Menu request={menu} onClose={() => setMenu(null)} />}
      {toast && (
        <div className="dock contacts-dock">
          <div className="toast" role="status">
            <Icon name="check" size={18} />
            <span>{toast}</span>
            <button type="button" onClick={() => setToast(null)}>
              {t("Done")}
            </button>
          </div>
        </div>
      )}
    </section>
  );
}

/** The server's line: a dot for how it is, when it synced and how many contacts; who signs in is under Details. */
function SourceStatus({ source }: { source: ContactsSource }) {
  const tone = source.needs_password || source.last_error ? "warm" : source.last_sync_at && !source.syncing ? "ok" : "quiet";
  const when = source.syncing
    ? t("Syncing…")
    : source.needs_password
      ? t("Password needed")
      : source.last_error
        ? t("Sync failed")
        : source.last_sync_at
          ? t("Synced {when}", { when: syncedAgo(source.last_sync_at) })
          : t("Not synced yet");
  return (
    <span className="contacts-status muted small" aria-live="polite">
      <i className={`contacts-dot ${tone}`} aria-hidden="true" />
      <span>
        {when} · {tn(countOf(source), "1 contact", "{count} contacts")}
      </span>
    </span>
  );
}

/** The day a file was imported. */
const importedOn = (ms: number) => new Date(ms).toLocaleDateString(appLocale(), { day: "numeric", month: "short" });

/** When it last synced: just now, minutes ago, the time today, else the day. */
export function syncedAgo(ms: number, now = Date.now()): string {
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return t("just now");
  if (minutes < 60) return tn(minutes, "1 min ago", "{count} min ago");
  return listDate(ms, now);
}

/**
 * Connecting a server: where it is, found from the mail address unless
 * typed; the sign-in, asked only when the mail password is refused or the
 * account has none; then which of its books to use.
 */
function ConnectFlow({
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
  const [address, setAddress] = useState(source?.url ?? account.email);
  const [username, setUsername] = useState(source && source.username !== accountUser ? source.username : "");
  const [which, setWhich] = useState<"mail" | "own">(oauth || source?.own_password ? "own" : "mail");
  const [password, setPassword] = useState("");
  const [signIn, setSignIn] = useState(oauth || source !== null);
  const [notFound, setNotFound] = useState(false);
  // A server the domain names, elsewhere: the password goes there once the person agrees.
  const [elsewhere, setElsewhere] = useState<string | null>(null);
  const [found, setFound] = useState<{ url: string; books: FoundBook[] } | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [busy, setBusy] = useState<"finding" | "connecting" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const domain = domainOf(account.email);
  // A mail address looks the server up from the account; anything else is the server.
  const typed = address.trim();
  const url = typed.includes("@") ? "" : typed;
  // Its own password: a new one typed, else the one kept, for the server it was given for.
  const kept = Boolean(source?.own_password && url && serverOf(url) === serverOf(source.url));
  const needsPassword = which === "own" && !password && !kept;
  const login = (at: string) => ({
    accountId: account.id,
    url: at,
    username,
    password: which === "own" && password ? password : null,
    mailPassword: which === "mail",
  });

  const find = (event: FormEvent) => {
    event.preventDefault();
    if (typed.includes("@") && typed.toLowerCase() !== account.email.toLowerCase()) {
      setError(t("Give the server's address, or {address}.", { address: account.email }));
      return;
    }
    void lookUp(url);
  };
  const lookUp = async (at: string) => {
    setBusy("finding");
    setError(null);
    try {
      const result = await discoverContacts(login(at));
      if (result.confirm) {
        setElsewhere(result.url);
        return;
      }
      setElsewhere(null);
      setFound(result);
      setNotFound(false);
      setChosen(result.books.filter((book) => book.suggested).map((book) => book.url));
    } catch (failure) {
      const problem = String(failure);
      if (problem.includes("no contacts server was found")) {
        setNotFound(true);
        setAddress("");
      } else {
        if (problem.includes("refused the user name or password")) {
          setSignIn(true);
          // Agreed to already: asked again with another password, it is this one.
          if (elsewhere) {
            setAddress(at);
            setElsewhere(null);
          }
        }
        setError(serviceError(problem));
      }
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
      setError(serviceError(String(failure)));
      setBusy(null);
    }
  };

  if (found) {
    return (
      <div className="account-form login-form contacts-flow">
        <div className="contacts-found" role="status">
          <Icon name="check" size={18} />
          <span>{t("Found at {host}", { host: hostOf(found.url) })}</span>
          <button type="button" className="link" onClick={() => setFound(null)} disabled={busy !== null}>
            {t("Change")}
          </button>
        </div>
        <ul className="contacts-books" aria-label={t("Address books")}>
          {found.books.map((book) => (
            <li key={book.url}>
              <label className="contacts-check">
                <input
                  type="checkbox"
                  checked={chosen.includes(book.url)}
                  onChange={(event) =>
                    setChosen((now) => (event.target.checked ? [...now, book.url] : now.filter((one) => one !== book.url)))
                  }
                />
                <span className="contacts-book">
                  <strong>{bookName(book)}</strong>
                </span>
              </label>
              {!book.suggested && (
                <span className="muted small contacts-made">
                  <Icon name="lock" size={13} />
                  {t("Made by the server")}
                </span>
              )}
            </li>
          ))}
        </ul>
        <p aria-live="polite" className={error ? "form-status error" : "form-status"}>
          {busy === "connecting" ? t("Connecting…") : error ?? t("Synced every 30 minutes. Read-only: Regards never changes them.")}
        </p>
        <div className="dialog-actions">
          <button type="button" className="btn small" onClick={() => setFound(null)} disabled={busy !== null}>
            {t("Back")}
          </button>
          <button type="button" className="btn small primary" onClick={() => void connect()} disabled={busy !== null || chosen.length === 0}>
            {t("Connect")}
          </button>
        </div>
      </div>
    );
  }

  if (elsewhere) {
    const host = hostOf(elsewhere);
    return (
      <div className="account-form login-form contacts-flow">
        <div className="contacts-warn" role="status">
          <Icon name="warning" size={18} />
          <div>
            <strong>{t("{domain} says its contacts are at {host}.", { domain, host })}</strong>
            <span>
              {t("That server is not on {domain}. Your password goes there only if you continue: check that it is your provider's.", { domain })}
            </span>
          </div>
        </div>
        <p aria-live="polite" className={error ? "form-status error" : "form-status"}>
          {busy === "finding" ? t("Asking {host} for its address books…", { host }) : error}
        </p>
        <div className="dialog-actions">
          <button type="button" className="btn small" onClick={() => setElsewhere(null)} disabled={busy !== null}>
            {t("Back")}
          </button>
          <button type="button" className="btn small primary" onClick={() => void lookUp(elsewhere)} disabled={busy !== null}>
            {t("Sign in to {host}", { host })}
          </button>
        </div>
      </div>
    );
  }

  return (
    <form className="account-form login-form contacts-flow" onSubmit={find}>
      {notFound && (
        <div className="contacts-warn" role="status">
          <Icon name="warning" size={18} />
          <div>
            <strong>{t("No contacts server was found for {domain}.", { domain })}</strong>
            <span>{t("Enter its address: your provider's help pages give it, under CardDAV.")}</span>
          </div>
        </div>
      )}
      <label>
        {notFound ? t("Server address") : t("Server, or your mail address")}
        <input
          className="input"
          value={address}
          onChange={(event) => setAddress(event.target.value)}
          placeholder={notFound ? t("Such as sync.infomaniak.com, or your Nextcloud's address.") : undefined}
          autoComplete="url"
          spellCheck={false}
        />
        {!notFound && (
          <span className="muted small">
            {t("Leave your address: Regards looks where {domain} keeps its contacts. Or type the server's address.", { domain })}
          </span>
        )}
      </label>
      {signIn ? (
        <>
          {!oauth && (
            <Choice
              label={t("Sign-in")}
              value={which}
              options={[
                { id: "mail", label: t("The mail password") },
                { id: "own", label: t("A password of its own") },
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
                placeholder={kept ? t("Leave empty to keep the saved one") : undefined}
                autoComplete="current-password"
              />
              <span className="muted small">{t("iCloud and Fastmail want an app password, made in the account's security settings.")}</span>
            </label>
          )}
          <label>
            {t("User name, if it is not {user}", { user: accountUser })}
            <input className="input" value={username} onChange={(event) => setUsername(event.target.value)} autoComplete="username" spellCheck={false} />
          </label>
        </>
      ) : (
        <button type="button" className="link contacts-signin" onClick={() => setSignIn(true)}>
          {t("Signs in with the mail password. Another password or user name?")}
        </button>
      )}
      <p aria-live="polite" className={error ? "form-status error" : "form-status"}>
        {busy === "finding"
          ? url
            ? t("Asking {host} for its address books…", { host: serverOf(url) })
            : t("Looking up {domain}: known providers, then .well-known/carddav, then DNS.", { domain })
          : error}
      </p>
      <div className="dialog-actions">
        <button type="button" className="btn small" onClick={onCancel} disabled={busy !== null}>
          {t("Cancel")}
        </button>
        <button type="submit" className="btn small primary" disabled={busy !== null || needsPassword || !typed}>
          {t("Look up")}
        </button>
      </div>
    </form>
  );
}
