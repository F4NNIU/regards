// @vitest-environment jsdom
// The Outbox rendered with a message that went but whose copy the server kept
// refusing (#494): it says so and why, and offers Try again or letting it go.
// It is never offered to be sent, edited or called back again.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { OutboxEntry } from "./compose";

const calls: [string, Record<string, unknown> | undefined][] = [];
const invoke = vi.fn((command: string, args?: Record<string, unknown>): Promise<unknown> => {
  calls.push([command, args]);
  return Promise.resolve(command === "outbox_dismiss" ? { dismissed: true, undo: null } : { queued: true });
});
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
const { OutboxList } = await import("./OutboxList");

const notSaved: OutboxEntry = {
  id: 7,
  account_id: "a1",
  draft_id: null,
  subject: "Photos from Saturday",
  recipients: [{ name: "Lena Brandt", address: "lena@brandt.example" }],
  state: "copy_failed",
  undo_until: 0,
  send_at: null,
  next_attempt_at: 0,
  attempts: 1,
  last_error: "unexpected server behaviour: APPEND failed: [OVERQUOTA] Mailbox is full",
  executor: "device",
};

afterEach(() => {
  cleanup();
  calls.length = 0;
});

describe("a sent message not saved in Sent", () => {
  it("says it went, and why its copy is missing", () => {
    render(<OutboxList entries={[notSaved]} onEdit={() => {}} onFailed={() => {}} />);
    const said = screen.getByText(/Sent, but no copy could be saved in Sent/);
    expect(said.textContent).toContain("[OVERQUOTA] Mailbox is full");
    expect(said.className).toContain("bad");
    for (const name of ["Send again", "Edit", "Call it back", "Discard"]) {
      expect(screen.queryByRole("button", { name })).toBeNull();
    }
  });

  it("tries the copy again, or lets it go", async () => {
    render(<OutboxList entries={[notSaved]} onEdit={() => {}} onFailed={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(calls).toContainEqual(["outbox_copy_again", { id: 7 }]));
    fireEvent.click(screen.getByRole("button", { name: "Don't keep a copy" }));
    await waitFor(() => expect(calls).toContainEqual(["outbox_dismiss", { id: 7 }]));
    expect(calls.some(([command]) => command === "outbox_send_again")).toBe(false);
  });

  it("has a reason even when none was kept", () => {
    render(<OutboxList entries={[{ ...notSaved, last_error: null }]} onEdit={() => {}} onFailed={() => {}} />);
    expect(screen.getByText("Sent, but no copy could be saved in Sent.")).toBeTruthy();
  });
});
