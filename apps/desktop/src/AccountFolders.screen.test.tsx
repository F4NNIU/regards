// @vitest-environment jsdom
// Settings › Accounts › Details › Folders rendered: each role with its folder,
// a refusal with Try again, and another folder chosen, then undone.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

type View = { role: string; mailbox_id: number | null; chosen: boolean; automatic: number | null; refusal: string | null };
const FOLDERS = [
  { id: 1, name: "INBOX", delimiter: "/", role: "inbox", selectable: true, unread: 0 },
  { id: 2, name: "Sent", delimiter: "/", role: "sent", selectable: true, unread: 0 },
  { id: 3, name: "Trash", delimiter: "/", role: "trash", selectable: true, unread: 0 },
  { id: 4, name: "Archives", delimiter: "/", role: "archive", selectable: true, unread: 0 },
  { id: 5, name: "Spam", delimiter: "/", role: "junk", selectable: true, unread: 0 },
  { id: 6, name: "Clients", delimiter: "/", role: null, selectable: false, unread: 0 },
  { id: 7, name: "Clients/Invoices", delimiter: "/", role: null, selectable: true, unread: 0 },
];
let folders = FOLDERS.map((folder) => ({ ...folder }));
let roles: View[] = [];
const calls: [string, Record<string, unknown> | undefined][] = [];

const fresh = (): View[] => [
  { role: "sent", mailbox_id: 2, chosen: false, automatic: 2, refusal: null },
  { role: "drafts", mailbox_id: null, chosen: false, automatic: null, refusal: "CREATE failed: Permission denied" },
  { role: "trash", mailbox_id: 3, chosen: false, automatic: 3, refusal: null },
  { role: "archive", mailbox_id: 4, chosen: false, automatic: 4, refusal: null },
  { role: "junk", mailbox_id: 5, chosen: false, automatic: 5, refusal: null },
];
const set = (role: string, change: Partial<View>) => {
  roles = roles.map((view) => (view.role === role ? { ...view, ...change } : view));
};

const invoke = vi.fn((command: string, args?: Record<string, unknown>): Promise<unknown> => {
  calls.push([command, args]);
  switch (command) {
    case "mailbox_roles":
      return Promise.resolve({ roles });
    case "mailbox_list":
      return Promise.resolve({ mailboxes: folders, sync: null });
    case "mailbox_set_role": {
      const id = args?.mailboxId as number | null;
      for (const folder of folders) if (folder.role === args?.role) folder.role = null;
      const to = folders.find((folder) => folder.id === (id ?? 4));
      if (to) to.role = args?.role as string;
      set(String(args?.role), { mailbox_id: id ?? 4, chosen: id !== null });
      return Promise.resolve({ roles });
    }
    case "mailbox_make_role":
      folders.push({ id: 8, name: "Drafts", delimiter: "/", role: "drafts", selectable: true, unread: 0 });
      set("drafts", { mailbox_id: 8, automatic: 8, refusal: null });
      return Promise.resolve({ roles });
    default:
      return Promise.resolve(null);
  }
});
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
const { AccountFolders } = await import("./AccountFolders");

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

beforeEach(() => {
  folders = FOLDERS.map((folder) => ({ ...folder }));
  roles = fresh();
  calls.length = 0;
});
afterEach(cleanup);

describe("an account's folders", () => {
  it("show the folder for each role, and why one is missing", async () => {
    render(<AccountFolders account={account} />);
    expect((await screen.findByRole("combobox", { name: "Folder for Sent" })).textContent).toContain("Sent");
    expect(screen.getByRole("combobox", { name: "Folder for Archive" }).textContent).toContain("Archives");
    expect(screen.getByRole("combobox", { name: "Folder for Junk" }).textContent).toContain("Spam");
    expect(screen.getByRole("combobox", { name: "Folder for Drafts" }).textContent).toContain("None");
    const warning = screen.getByRole("status");
    expect(warning.textContent).toContain("The server would not make this folder.");
    expect(warning.textContent).toContain("“Permission denied”");
    expect(warning.textContent).toContain("your drafts stay on this computer");
  });

  it("ask the server again for a folder it refused", async () => {
    render(<AccountFolders account={account} />);
    fireEvent.click(await screen.findByRole("button", { name: "Try again" }));
    await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
    expect(calls).toContainEqual(["mailbox_make_role", { accountId: "a1", role: "drafts" }]);
    expect(screen.getByRole("combobox", { name: "Folder for Drafts" }).textContent).toContain("Drafts");
  });

  it("offer only folders that hold mail and serve no other role", async () => {
    render(<AccountFolders account={account} />);
    fireEvent.click(await screen.findByRole("combobox", { name: "Folder for Archive" }));
    const offered = within(screen.getByRole("listbox")).getAllByRole("option").map((option) => option.textContent);
    expect(offered).toEqual(["Archives", "Clients/Invoices"]);
  });

  it("take another folder, then give the role back to Regards's own", async () => {
    render(<AccountFolders account={account} />);
    fireEvent.click(await screen.findByRole("combobox", { name: "Folder for Archive" }));
    fireEvent.click(screen.getByRole("option", { name: "Clients/Invoices" }));
    await waitFor(() => expect(screen.getByRole("combobox", { name: "Folder for Archive" }).textContent).toContain("Clients/Invoices"));
    expect(calls).toContainEqual(["mailbox_set_role", { accountId: "a1", role: "archive", mailboxId: 7 }]);

    fireEvent.click(screen.getByRole("combobox", { name: "Folder for Archive" }));
    fireEvent.click(screen.getByRole("option", { name: "Regards's choice: Archives" }));
    await waitFor(() => expect(screen.getByRole("combobox", { name: "Folder for Archive" }).textContent).toContain("Archives"));
    expect(calls).toContainEqual(["mailbox_set_role", { accountId: "a1", role: "archive", mailboxId: null }]);
  });
});
