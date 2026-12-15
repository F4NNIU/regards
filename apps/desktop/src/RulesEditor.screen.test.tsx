// @vitest-environment jsdom
// Folder rules editor: listing, creating, toggling, reordering, and running rules against the inbox.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountMail } from "./mail";
import type { Rule } from "./rules";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const { RulesEditor } = await import("./RulesEditor");

Element.prototype.scrollIntoView = () => {};

const ACCOUNTS: AccountMail[] = [
  {
    account: {
      id: "a1",
      display_name: "Ada",
      email: "ada@example.test",
      username: "ada",
      imap: { host: "imap.example.test", port: 993, security: "tls" },
      smtp: { host: "smtp.example.test", port: 587, security: "starttls" },
      imap_capabilities: [],
      created_at: 1,
      agent_access: "off",
      needs_sign_in: false,
    },
    mailboxes: [
      { id: 1, name: "INBOX", delimiter: "/", role: "inbox", selectable: true, unread: 2 },
      { id: 2, name: "Receipts", delimiter: "/", role: null, selectable: true, unread: 0 },
      { id: 3, name: "Alerts", delimiter: "/", role: null, selectable: true, unread: 0 },
    ],
    sync: { running: false, last_success_at: null, last_error: null, push_active: false },
    error: null,
  },
];

let stored: Rule[] = [];

beforeEach(() => {
  stored = [
    {
      id: 10,
      account_id: "a1",
      name: "Invoices",
      enabled: true,
      match_mode: "all",
      conditions: [{ field: "subject", op: "contains", value: "invoice" }],
      target_mailbox_id: 2,
      mark_read: true,
      position: 0,
      updated_at: 1,
    },
  ];
  invoke.mockReset();
  invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (command === "rule_list") return { rules: stored };
    if (command === "rule_save") {
      const input = args?.rule as Record<string, unknown>;
      const saved: Rule = {
        id: (input.id as number | undefined) ?? 11,
        account_id: input.account_id as string,
        name: input.name as string,
        enabled: input.enabled as boolean,
        match_mode: input.match_mode as Rule["match_mode"],
        conditions: input.conditions as Rule["conditions"],
        target_mailbox_id: input.target_mailbox_id as number,
        mark_read: input.mark_read as boolean,
        position: stored.length,
        updated_at: 2,
      };
      const existing = stored.findIndex((r) => r.id === saved.id);
      if (existing >= 0) stored[existing] = saved;
      else stored = [...stored, saved];
      return saved;
    }
    if (command === "rule_run") {
      return { matched: 2, moved: 2, undo: { id: 99, description: "Sorted by rules (2 messages)" } };
    }
    if (command === "undo_apply") return { undone: 2, skipped: 0 };
    if (command === "rule_remove") {
      stored = stored.filter((r) => r.id !== args?.id);
      return { removed: true };
    }
    return {};
  });
});

afterEach(cleanup);

describe("folder rules editor", () => {
  it("lists rules, creates a new rule, and runs rules on the inbox with undo", async () => {
    render(<RulesEditor accounts={ACCOUNTS} />);

    expect(await screen.findByText("Invoices")).toBeTruthy();
    expect(screen.getByText(/Receipts/)).toBeTruthy();

    // Create a second rule.
    fireEvent.click(screen.getByRole("button", { name: "New rule" }));
    fireEvent.change(screen.getByPlaceholderText("Enter a rule name"), { target: { value: "Cloud alerts" } });
    fireEvent.change(screen.getByLabelText("Match text"), { target: { value: "@cloud.example" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));

    expect(await screen.findByText("Cloud alerts")).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith(
      "rule_save",
      expect.objectContaining({
        rule: expect.objectContaining({
          account_id: "a1",
          name: "Cloud alerts",
          target_mailbox_id: 2,
          conditions: [{ field: "from", op: "contains", value: "@cloud.example" }],
        }),
      }),
    );

    // Run rules on inbox and undo the run.
    fireEvent.click(screen.getByRole("button", { name: "Run rules on inbox" }));
    expect(await screen.findByText("Sorted by rules (2 messages)")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("undo_apply", { id: 99 }));
    expect(await screen.findByText("Undone.")).toBeTruthy();
  });

  it("says in one sentence what a rule does", async () => {
    render(<RulesEditor accounts={ACCOUNTS} />);
    expect(await screen.findByText("Subject contains “invoice” → Receipts · Mark as read")).toBeTruthy();
  });

  it("keeps a rule whose folder is gone, and asks for another before turning it on", async () => {
    stored = [{ ...stored[0], target_mailbox_id: null, enabled: false }];
    render(<RulesEditor accounts={ACCOUNTS} />);
    expect(await screen.findByText("Its folder is gone: choose another.")).toBeTruthy();

    // Turning it on opens it, waiting for a folder: nothing is saved yet.
    fireEvent.click(screen.getByRole("switch", { name: "Enable Invoices" }));
    expect(await screen.findByText("Choose a folder")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
    expect(invoke).not.toHaveBeenCalledWith("rule_save", expect.anything());
  });
});
