import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

/**
 * Contacts from the person's CardDAV server (ADR-0022), read-only: each
 * account may connect one, whose address books the daemon syncs, and may
 * import `.vcf` files. They show on the sender's card, as photos on
 * avatars, and among the suggestions as one types a recipient.
 */

/** A book found on a server, before it is connected. */
export interface FoundBook {
  url: string;
  name?: string;
  /** False for the books a server makes itself (Nextcloud's "Recently contacted"). */
  suggested: boolean;
}

export interface ContactsBook {
  url: string;
  name?: string;
  /** Synced and shown. */
  used: boolean;
  /** Its people (not groups). */
  count: number;
}

/** An account's contacts server. */
export interface ContactsSource {
  account_id: string;
  url: string;
  username: string;
  /** A password of its own; else the account's mail password. */
  own_password: boolean;
  books: ContactsBook[];
  last_sync_at?: number;
  /** What went wrong at the last sync, in words. */
  last_error?: string;
  /** The server refused the login: nothing more is tried until it is entered again. */
  needs_password: boolean;
  syncing: boolean;
}

/** A book imported from a `.vcf` file: used, never synced. */
export interface ContactsImported {
  account_id: string;
  /** `file:` and the file's name. */
  url: string;
  /** The file's name. */
  name?: string;
  count: number;
  /** When, in milliseconds. */
  imported_at: number;
}

/** Every account's server, and the books imported from files. */
export interface ContactsState {
  sources: ContactsSource[];
  imported: ContactsImported[];
}

export interface Labelled {
  value: string;
  label?: string;
}

export interface Contact {
  account_id: string;
  /** Its address book's name. */
  book?: string;
  name?: string;
  nickname?: string;
  organization?: string;
  title?: string;
  emails: Labelled[];
  phones: Labelled[];
  /** Postal addresses, each as one line. */
  addresses?: Labelled[];
  categories: string[];
  has_photo: boolean;
}

/** The login to try: omitted parts are the account's (its user name, its mail password). */
export interface ContactsLogin {
  accountId: string;
  url?: string | null;
  username?: string | null;
  /** A password for the contacts server alone. */
  password?: string | null;
  /** Use the mail password even if another was kept. */
  mailPassword?: boolean;
}

/** Why a server could not be used (the daemon's `data.reason`). */
export type ContactsFailure =
  | "not_found"
  | "not_offered"
  | "not_card_dav"
  | "no_books"
  | "auth_failed"
  | "connect"
  | "tls"
  | "timeout"
  | "server";

const login = (input: ContactsLogin) => ({
  accountId: input.accountId,
  url: input.url?.trim() || null,
  username: input.username?.trim() || null,
  password: input.password || null,
  mailPassword: input.mailPassword ?? false,
});

/**
 * Where an account's books are, for a login. Saves nothing. With `confirm`,
 * the server is not on the address's domain and got no password yet: ask
 * again with its `url` once the person agrees.
 */
export const discoverContacts = (input: ContactsLogin) =>
  invoke<{ url: string; books: FoundBook[]; confirm?: boolean }>("contacts_discover", login(input));

/** Connect the server: the login is kept and the books chosen (else the suggested ones) are synced. */
export const connectContacts = (input: ContactsLogin, books: string[] | null) =>
  invoke<ContactsSource>("contacts_connect", { ...login(input), books }).then((source) => {
    void refreshPhotos();
    return source;
  });

/** Use these books, by address, and not the others. */
export const setContactBooks = (accountId: string, books: string[]) =>
  invoke<ContactsSource>("contacts_set_books", { accountId, books }).then((source) => {
    forgetPhotos();
    return source;
  });

/** Forget the server, its contacts and its password. */
/** Ask the server for its address books again: new ones listed and not used, gone ones removed. */
export const refreshContactBooks = (accountId: string) => invoke<ContactsSource>("contacts_refresh_books", { accountId });

export const disconnectContacts = (accountId: string) =>
  invoke<{ removed: boolean }>("contacts_disconnect", { accountId }).then((result) => {
    void refreshPhotos();
    return result;
  });

/** Sync now: one account's server, or all. */
export const syncContacts = (accountId: string | null = null) => invoke<void>("contacts_sync", { accountId });

/** Every account's server, and the books imported from files, in the order of the accounts. */
export const contactsStatus = () =>
  invoke<ContactsState>("contacts_status").then((result) => ({ sources: result.sources, imported: result.imported ?? [] }));

/**
 * Pick a `.vcf` file in the system's dialog and import it as one of the
 * account's books; a file of the same name imported before is replaced.
 * Null if the person cancelled.
 */
export const importContacts = (accountId: string) =>
  invoke<{ book: ContactsImported; skipped: number } | null>("contacts_import", { accountId }).then((result) => {
    if (result) void refreshPhotos();
    return result;
  });

/** Remove a book imported from a file, with its contacts. */
export const removeImportedContacts = (accountId: string, url: string) =>
  invoke<{ removed: boolean }>("contacts_remove_import", { accountId, url }).then((result) => {
    void refreshPhotos();
    return result;
  });

/** The contacts with this address. */
export const lookupContacts = (address: string) =>
  invoke<{ contacts: Contact[] }>("contacts_lookup", { address }).then((result) => result.contacts);

/**
 * Save a sender as a `.vcf` file in the system's dialog, for the contacts
 * app to take in (Regards never writes to the server). The path, or null
 * when the dialog was cancelled.
 */
export const saveContactCard = (name: string | null, address: string) =>
  invoke<string | null>("contact_save", { name: name ?? "", address });

// --- Photos, for avatars ------------------------------------------------------

/** Addresses asked at once, at most (the daemon's limit). */
const BATCH = 100;
/** A photo, or none, is asked again after this long. */
const KEPT_MS = 10 * 60 * 1000;

interface Kept {
  /** A data URL, or null: no photo. */
  url: string | null;
  /** In the person's contacts, photo or not. */
  known: boolean;
  at: number;
}

const kept = new Map<string, Kept>();
const waiting = new Set<string>();
const listeners = new Set<() => void>();
let flushing: number | undefined;
/** Off until some account has contacts: until then nothing is asked. */
let photosOn = false;

/** Ask again for every photo: a server synced, or its books changed. */
export function forgetPhotos(): void {
  kept.clear();
  for (const listener of listeners) listener();
}

/** Whether any account has contacts, from a server or a file: photos are asked for only then. */
export async function refreshPhotos(): Promise<void> {
  let on = false;
  try {
    const { sources, imported } = await contactsStatus();
    on = sources.length > 0 || imported.length > 0;
  } catch {
    // Without the daemon, no photos: the initials stay.
  }
  photosOn = on;
  forgetPhotos();
}

async function flush(): Promise<void> {
  flushing = undefined;
  const asked = [...waiting].slice(0, BATCH);
  for (const address of asked) waiting.delete(address);
  if (waiting.size > 0) flushing = window.setTimeout(() => void flush(), 0);
  const at = Date.now();
  let found: { address: string; media_type: string; data: string }[] = [];
  let known = new Set<string>();
  try {
    const result = await invoke<{ photos: typeof found; known?: string[] }>("contacts_photos", { addresses: asked });
    found = result.photos;
    known = new Set(result.known ?? []);
  } catch {
    // No photo is no harm: the initials stay.
  }
  for (const address of asked) kept.set(address, { url: null, known: known.has(address), at });
  for (const photo of found) kept.set(photo.address, { url: `data:${photo.media_type};base64,${photo.data}`, known: true, at });
  for (const listener of listeners) listener();
}

/** What is kept for an address, asking for it when it is not or it is old; null while no account has contacts. */
function keptOf(address: string): Kept | null {
  if (!photosOn) return null;
  const entry = kept.get(address);
  if (entry && Date.now() - entry.at < KEPT_MS) return entry;
  if (!waiting.has(address)) {
    waiting.add(address);
    flushing ??= window.setTimeout(() => void flush(), 30);
  }
  return entry ?? null;
}

function photoOf(address: string): string | null {
  return keptOf(address)?.url ?? null;
}

/** Follow what is kept for an address: a change re-renders. */
function useKept(address: string | null | undefined): string | null {
  const key = address?.trim().toLowerCase() || null;
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!key) return;
    const listener = () => setTick((tick) => tick + 1);
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }, [key]);
  return key;
}

/**
 * Whether this address is in the person's contacts: null while no account
 * has contacts (then nobody is "unknown") or until the answer comes.
 */
export function useKnownContact(address: string | null | undefined): boolean | null {
  const key = useKept(address);
  return key ? (keptOf(key)?.known ?? null) : null;
}

/** The photo of this address in the person's contacts, as a data URL; null when there is none. */
export function useContactPhoto(address: string | null | undefined): string | null {
  const key = useKept(address);
  return key ? photoOf(key) : null;
}
