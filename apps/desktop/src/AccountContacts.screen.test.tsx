// @vitest-environment jsdom
// Settings › Accounts › Details › Contacts rendered: nothing yet, a server
// connected from the mail address, and the server as a card afterwards.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const BOOKS = [
  { url: "https://dav.example.test/ab/me/contacts/", name: "Contacts", suggested: true },
  { url: "https://dav.example.test/ab/me/system/", name: "Users", suggested: false },
];
let source: Record<string, unknown> | null = null;
let imported: Record<string, unknown>[] = [];
const calls: [string, Record<string, unknown> | undefined][] = [];

const invoke = vi.fn((command: string, args?: Record<string, unknown>): Promise<unknown> => {
  calls.push([command, args]);
  switch (command) {
    case "contacts_status":
      return Promise.resolve({ sources: source ? [source] : [], imported });
    case "contacts_discover":
      if (args?.password === "wrong") return Promise.reject("the contacts server refused the user name or password");
      return Promise.resolve({ url: "https://dav.example.test/", books: BOOKS });
    case "contacts_connect":
      source = {
        account_id: "a1",
        url: "https://dav.example.test/",
        username: "sam@example.test",
        own_password: false,
        books: BOOKS.map((book) => ({ url: book.url, name: book.name, used: ((args?.books ?? []) as string[]).includes(book.url), count: 0 })),
        needs_password: false,
        syncing: false,
      };
      return Promise.resolve(source);
    case "contacts_sync":
      return Promise.resolve(null);
    case "contacts_refresh_books":
      source = { ...source, books: [...((source?.books ?? []) as unknown[]), { url: "https://dav.example.test/ab/me/shared/", name: "Shared", used: false, count: 0 }] };
      return Promise.resolve(source);
    case "contacts_photos":
      return Promise.resolve({ photos: [] });
    default:
      return Promise.resolve(null);
  }
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, convertFileSrc: (path: string) => path }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
const { AccountContacts } = await import("./AccountContacts");

const account = {
  id: "a1",
  display_name: "Sam",
  email: "sam@example.test",
  username: "sam@example.test",
  imap: { host: "mail.example.test", port: 993, security: "tls" as const },
  smtp: { host: "mail.example.test", port: 465, security: "tls" as const },
  imap_capabilities: [],
  created_at: 0,
};
const confirm = vi.fn(() => Promise.resolve(true));
const show = () => render(<AccountContacts account={account} confirm={confirm} />);

beforeEach(() => {
  source = null;
  imported = [];
  calls.length = 0;
  confirm.mockClear();
});
afterEach(cleanup);

describe("an account's contacts", () => {
  it("offer a server or a file while there is nothing", async () => {
    show();
    expect(await screen.findByRole("button", { name: "Connect a server…" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Import a .vcf file…" })).toBeTruthy();
  });

  it("find the server from the mail address, then connect the books chosen", async () => {
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Connect a server…" }));
    // The address is the account's: the daemon looks the server up from it.
    expect((screen.getByRole("textbox", { name: /Server, or your mail address/ }) as HTMLInputElement).value).toBe("sam@example.test");
    fireEvent.click(screen.getByRole("button", { name: "Look up" }));
    expect(await screen.findByText("Found at dav.example.test")).toBeTruthy();
    expect(calls.find(([command]) => command === "contacts_discover")?.[1]).toMatchObject({ url: null, mailPassword: true });
    // The server's own book is unchecked and marked.
    const users = screen.getByRole("checkbox", { name: "Users" }) as HTMLInputElement;
    expect(users.checked).toBe(false);
    expect(screen.getByText("Made by the server")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    // Connected: the server is a card with its host, and the books with their counts.
    expect(await screen.findByText("dav.example.test")).toBeTruthy();
    expect(calls.find(([command]) => command === "contacts_connect")?.[1]).toMatchObject({ books: [BOOKS[0].url] });
    expect(screen.getByText("Not used")).toBeTruthy();
  });

  it("ask before the password goes to a server elsewhere", async () => {
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Connect a server…" }));
    invoke.mockImplementationOnce(() => Promise.resolve({ url: "https://dav.elsewhere.test/", books: [], confirm: true }));
    fireEvent.click(screen.getByRole("button", { name: "Look up" }));
    expect(await screen.findByText("example.test says its contacts are at dav.elsewhere.test.")).toBeTruthy();
    // Back: nothing more is asked.
    calls.length = 0;
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.getByRole("button", { name: "Look up" })).toBeTruthy();
    expect(calls.some(([command]) => command === "contacts_discover")).toBe(false);
    // Agreed: that server is asked, by its address.
    invoke.mockImplementationOnce(() => Promise.resolve({ url: "https://dav.elsewhere.test/", books: [], confirm: true }));
    fireEvent.click(screen.getByRole("button", { name: "Look up" }));
    fireEvent.click(await screen.findByRole("button", { name: "Sign in to dav.elsewhere.test" }));
    expect(await screen.findByText("Found at dav.example.test")).toBeTruthy();
    expect(calls.find(([command]) => command === "contacts_discover")?.[1]).toMatchObject({ url: "https://dav.elsewhere.test/" });
  });

  it("ask for the sign-in only once the mail password is refused", async () => {
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Connect a server…" }));
    expect(screen.queryByRole("radiogroup", { name: "Sign-in" })).toBeNull();
    invoke.mockImplementationOnce(() => Promise.reject("the contacts server refused the user name or password"));
    fireEvent.click(screen.getByRole("button", { name: "Look up" }));
    expect(await screen.findByRole("radiogroup", { name: "Sign-in" })).toBeTruthy();
    expect(screen.getByText("the contacts server refused the user name or password")).toBeTruthy();
  });

  it("say what to do when the server refused the password", async () => {
    source = {
      account_id: "a1",
      url: "https://dav.example.test/",
      username: "sam@example.test",
      own_password: false,
      books: [{ url: BOOKS[0].url, name: "Contacts", used: true, count: 12 }],
      last_sync_at: 1,
      needs_password: true,
      syncing: false,
    };
    show();
    expect(await screen.findByText("The server refused the password.")).toBeTruthy();
    expect(screen.getByText(/Password needed · 12 contacts/)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Sync now" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Enter it…" }));
    // Changing the sign-in starts from the server kept, with the sign-in open.
    expect((screen.getByRole("textbox", { name: /Server, or your mail address/ }) as HTMLInputElement).value).toBe("https://dav.example.test/");
    expect(screen.getByRole("radiogroup", { name: "Sign-in" })).toBeTruthy();
  });

  it("ask for a password of its own again when the server is another one", async () => {
    source = {
      account_id: "a1",
      url: "https://dav.example.test/",
      username: "sam@example.test",
      own_password: true,
      books: [{ url: BOOKS[0].url, name: "Contacts", used: true, count: 3 }],
      needs_password: true,
      syncing: false,
    };
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Enter it…" }));
    const address = screen.getByRole("textbox", { name: /Server, or your mail address/ });
    const lookUp = screen.getByRole("button", { name: "Look up" }) as HTMLButtonElement;
    expect(lookUp.disabled).toBe(false);
    for (const other of ["dav.elsewhere.test", "sam@example.test"]) {
      fireEvent.change(address, { target: { value: other } });
      expect(lookUp.disabled).toBe(true);
      expect(screen.queryByPlaceholderText("Leave empty to keep the saved one")).toBeNull();
    }
    fireEvent.change(address, { target: { value: "dav.example.test" } });
    expect(lookUp.disabled).toBe(false);
  });

  it("list the server's books again from the menu, new ones not used", async () => {
    source = {
      account_id: "a1",
      url: "https://dav.example.test/",
      username: "sam@example.test",
      own_password: false,
      books: [{ url: BOOKS[0].url, name: "Contacts", used: true, count: 3 }],
      needs_password: false,
      syncing: false,
    };
    show();
    fireEvent.click(await screen.findByRole("button", { name: "More actions for the contacts server" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Refresh the list of books" }));
    expect(await screen.findByText("Shared")).toBeTruthy();
    expect(screen.getByText("The list of books is up to date.")).toBeTruthy();
    expect(calls.some(([command]) => command === "contacts_refresh_books")).toBe(true);
    expect(screen.getByRole("checkbox", { name: "Shared" }).hasAttribute("checked")).toBe(false);
  });

  it("show a file as a card, imported again after asking", async () => {
    imported = [{ account_id: "a1", url: "file:Outlook.vcf", name: "Outlook.vcf", count: 38, imported_at: 1 }];
    show();
    expect(await screen.findByText("Outlook.vcf")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Import again…" }));
    await waitFor(() => expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ title: "Replace the contacts from Outlook.vcf?" })));
    await waitFor(() => expect(calls.some(([command]) => command === "contacts_import")).toBe(true));
  });
});
