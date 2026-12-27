// @vitest-environment jsdom
// A message card in a conversation: its head folds it (#364), the only one
// too (#400), except on its own controls; a chevron shows its From/To/Cc/Date
// and its own subject (#346).
import { invoke } from "@tauri-apps/api/core";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Target } from "./actions";
import type { OutboxEntry } from "./compose";
import type { MessageDetail, MessageSummary, ThreadEntry } from "./accounts";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve(null)) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
// Light or dark: jsdom answers neither.
window.matchMedia ??= ((query: string) => ({
  matches: false,
  media: query,
  addEventListener: () => {},
  removeEventListener: () => {},
})) as unknown as typeof window.matchMedia;
const { ThreadMessage, UnsentReplies } = await import("./ReadingPane");

afterEach(cleanup);

const message: MessageSummary = {
  id: 7,
  mailbox_id: 1,
  uid: 7,
  subject: "Lunch?",
  from: { name: "Ada Lovelace", address: "ada@example.org" },
  to: [{ name: "Bob", address: "bob@example.org" }],
  received_at: Date.UTC(2026, 11, 3, 11),
  sent_at: Date.UTC(2026, 11, 3, 11),
  seen: true,
  flagged: false,
  answered: false,
  size: 100,
  pinned: false,
  aside: false,
  snoozed_until: null,
  remind_at: null,
  reminded: false,
  listed_at: Date.UTC(2026, 11, 3, 11),
} as MessageSummary;
const detail: MessageDetail = {
  message,
  mailbox_id: 1,
  to: message.to,
  cc: [],
  text: "Shall we?",
  has_html: false,
  remote_images: 0,
  attachments: [],
};
const entry: ThreadEntry = { message, mailbox_id: 1, mailbox_name: "Inbox", mailbox_role: "inbox" };

const card = ({
  onToggle,
  expanded = true,
  subject = message.subject,
}: {
  onToggle: () => void;
  expanded?: boolean;
  subject?: string;
}) => {
  const shown: MessageSummary = { ...message, subject };
  const shownDetail: MessageDetail = { ...detail, message: shown };
  const shownEntry: ThreadEntry = { ...entry, message: shown };
  const onSender = vi.fn();
  const onPalette = vi.fn();
  const { container } = render(
    <ThreadMessage
      entry={shownEntry}
      accountId="a"
      detail={{ state: "ready", detail: shownDetail }}
      expanded={expanded}
      otherFolder={false}
      onToggle={onToggle}
      actionsFor={() => []}
      onPalette={onPalette}
      onSender={onSender}
    />,
  );
  return { container, onSender, onPalette };
};

// Every card folds, the only one of a conversation too (#400).
describe("an open card", () => {
  it("folds from anywhere on its head, its time too", () => {
    const onToggle = vi.fn();
    const { container } = card({ onToggle });
    fireEvent.click(container.querySelector(".mail-head time") as HTMLElement);
    expect(onToggle).toHaveBeenCalledTimes(1);
    fireEvent.click(container.querySelector(".mail-head") as HTMLElement);
    expect(onToggle).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole("button", { name: /^Ada Lovelace/ }));
    expect(onToggle).toHaveBeenCalledTimes(3);
  });

  it("does not fold when text in its head was selected", () => {
    const onToggle = vi.fn();
    const { container } = card({ onToggle });
    const time = container.querySelector(".mail-head time") as HTMLElement;
    const range = document.createRange();
    range.selectNodeContents(time);
    window.getSelection()?.removeAllRanges();
    window.getSelection()?.addRange(range);
    fireEvent.click(time);
    expect(onToggle).not.toHaveBeenCalled();
    window.getSelection()?.removeAllRanges();
  });

  it("does not fold from its own controls", () => {
    const onToggle = vi.fn();
    const { onSender, onPalette } = card({ onToggle });
    fireEvent.click(screen.getByRole("button", { name: "About Ada Lovelace" }));
    expect(onSender).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "More" }));
    expect(onPalette).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Show details" }));
    expect(onToggle).not.toHaveBeenCalled();
  });

  it("shows and hides its details with the chevron", () => {
    const { container } = card({ onToggle: vi.fn() });
    const chevron = screen.getByRole("button", { name: "Show details" });
    expect(chevron.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(chevron);
    const details = container.querySelector("dl.mail-details");
    expect(details?.id).toBe("mail-details-7");
    expect(chevron.getAttribute("aria-controls")).toBe("mail-details-7");
    expect(screen.getByRole("button", { name: "Hide details" }).getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Hide details" }));
    expect(container.querySelector("dl.mail-details")).toBeNull();
  });

  it("shows its own subject under its date", () => {
    const { container } = card({ onToggle: vi.fn() });
    fireEvent.click(screen.getByRole("button", { name: "Show details" }));
    const details = container.querySelector("dl.mail-details") as HTMLElement;
    const labels = [...details.querySelectorAll("dt")].map((dt) => dt.textContent);
    expect(labels).toEqual(["From", "To", "Date", "Subject"]);
    expect(details.textContent).toContain("Lunch?");
  });

  it("says (no subject) when the message has none", () => {
    const { container } = card({ onToggle: vi.fn(), subject: "" });
    fireEvent.click(screen.getByRole("button", { name: "Show details" }));
    const details = container.querySelector("dl.mail-details") as HTMLElement;
    expect(details.textContent).toContain("(no subject)");
  });
});

// A card's ⋯ is about that one message, whatever else the conversation holds (#546).
describe("a card of a conversation of several messages", () => {
  const inThread = (otherFolder: boolean) => {
    const actionsFor = vi.fn<(target: Target) => never[]>(() => []);
    const { container } = render(
      <ThreadMessage
        entry={entry}
        accountId="a"
        detail={{ state: "ready", detail }}
        expanded
        otherFolder={otherFolder}
        onToggle={vi.fn()}
        actionsFor={actionsFor}
        onPalette={vi.fn()}
        conversation={{ openAll: vi.fn(), foldOlder: vi.fn(), print: vi.fn() }}
      />,
    );
    return { container, target: actionsFor.mock.lastCall?.[0] };
  };

  it("acts on its message alone", () => {
    const { target } = inThread(false);
    expect(target).toMatchObject({ ids: [7], scope: "message" });
    expect(target?.conversation).toBeUndefined();
  });

  it("says its folder when it is in another one than the open message", () => {
    expect(inThread(true).container.querySelector(".mail-head .mail-folder")?.textContent).toBe("Inbox");
    cleanup();
    expect(inThread(false).container.querySelector(".mail-head .mail-folder")).toBeNull();
  });
});

// A reply scheduled or not sent shows where it will go, with what the Outbox offers (#545).
describe("a reply in the Outbox, in its conversation", () => {
  const waiting: OutboxEntry = {
    id: 5,
    account_id: "a",
    draft_id: 3,
    subject: "Re: Lunch?",
    recipients: [{ name: "Ada Lovelace", address: "ada@example.org" }],
    state: "queued",
    undo_until: 0,
    send_at: Date.now() + 3_600_000,
    next_attempt_at: Date.now() + 3_600_000,
    attempts: 0,
    last_error: null,
  };
  const show = (entry: OutboxEntry) => {
    const onEdit = vi.fn();
    const onFailed = vi.fn();
    render(<UnsentReplies unsent={[{ entry, preview: "Yes, at noon." }]} host={{ onEdit, onFailed }} />);
    return { onEdit, onFailed };
  };

  it("says when it goes, and can be edited", async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ draft_id: 3 });
    const { onEdit } = show(waiting);
    expect(screen.getByText("Yes, at noon.")).toBeTruthy();
    expect(screen.getByText(/^Sends /)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    await waitFor(() => expect(onEdit).toHaveBeenCalledWith(3));
    expect(invoke).toHaveBeenCalledWith("outbox_undo", { id: 5 });
  });

  it("says that it was not sent", () => {
    show({ ...waiting, state: "failed", send_at: null, attempts: 1 });
    expect(screen.getByText(/^Not sent/).className).toContain("bad");
    expect(screen.getByRole("button", { name: "Discard" })).toBeTruthy();
  });
});

describe("a folded card", () => {
  it("is one line, and opens again from it", () => {
    const onToggle = vi.fn();
    const { container } = card({ onToggle, expanded: false });
    expect(container.querySelector(".mail-head")).toBeNull();
    const line = container.querySelector(".mail-line") as HTMLElement;
    expect(line.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(line);
    expect(onToggle).toHaveBeenCalledTimes(1);
  });
});
