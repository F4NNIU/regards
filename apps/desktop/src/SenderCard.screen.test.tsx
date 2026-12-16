// @vitest-environment jsdom
// The sender's card rendered: the person first, their standing, their
// recent mail, the actions; the mail rules folded under one line each.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

let contacts: Record<string, unknown>[] = [];
let sender = { address: "lena@example.net", policy: null as string | null, priority: false, written_to: true, blocked: false, quiet: false, first_at: Date.UTC(2024, 2, 12, 9), received: 39 };
const calls: string[] = [];

const invoke = vi.fn((command: string): Promise<unknown> => {
  calls.push(command);
  switch (command) {
    case "message_explain":
      return Promise.resolve({ section: "people", reason: "written_to", sender, domain: null });
    case "contacts_lookup":
      return Promise.resolve({ contacts });
    case "search_messages":
      return Promise.resolve({
        messages: [
          { id: 7, subject: "Re: Garden plot schedule", from: null, received_at: Date.now() - 3_600_000 },
          { id: 5, subject: "Seedlings for the north beds", from: null, received_at: Date.now() - 86_400_000 },
        ],
        top: [],
        next: null,
        indexing: 0,
      });
    case "note_settings":
      return Promise.resolve({ on: false });
    case "contact_save":
      return Promise.resolve("C:\\Users\\sam\\Downloads\\Lena.vcf");
    default:
      return Promise.resolve(null);
  }
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, convertFileSrc: (path: string) => path }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
const { SenderCard } = await import("./SenderCard");

const request = {
  anchor: { rect: { left: 10, top: 10, right: 40, bottom: 40, width: 30, height: 30 } as DOMRect },
  messageId: 7,
  accountId: "a1",
  person: { name: "Lena Okafor", address: "lena@example.net" },
};
const show = (onSearch = vi.fn()) =>
  render(<SenderCard request={request} onClose={() => {}} onWrite={() => {}} onSearch={onSearch} onBlocked={() => {}} onFailed={() => {}} />);

beforeEach(() => {
  contacts = [];
  sender = { ...sender, priority: false, blocked: false };
  calls.length = 0;
});
afterEach(cleanup);

describe("the sender's card", () => {
  it("puts the person first, then their recent mail, with the rules folded", async () => {
    show();
    expect(await screen.findByText("Not in your contacts")).toBeTruthy();
    expect(await screen.findByText("Re: Garden plot schedule")).toBeTruthy();
    expect(screen.getByRole("button", { name: /Save as .vcf/ })).toBeTruthy();
    // The rules are one line each until opened.
    const fold = screen.getByText("Mail from Lena").closest("details") as HTMLDetailsElement;
    expect(fold.open).toBe(false);
    expect(fold.querySelector("summary .muted")?.textContent).toBe("Sorted automatically");
    fireEvent.click(screen.getByText("Mail from Lena"));
    expect(fold.open).toBe(true);
    expect(screen.getByRole("combobox", { name: "Where their mail goes" })).toBeTruthy();
  });

  it("names the book and the role for someone in the contacts, and offers no .vcf", async () => {
    contacts = [
      {
        account_id: "a1",
        book: "Family",
        name: "Lena Okafor",
        organization: "Garden Club",
        title: "Treasurer",
        emails: [{ value: "lena@example.net" }, { value: "lena@gardenclub.example", label: "work" }],
        phones: [{ value: "+41 22 000 00 00", label: "cell" }],
        addresses: [{ value: "Rue du Jardin 3, 1201 Genève", label: "home" }],
        categories: [],
        has_photo: false,
      },
    ];
    sender = { ...sender, priority: true };
    show();
    expect(await screen.findByText("In your contacts · Family")).toBeTruthy();
    expect(screen.getByText("Treasurer · Garden Club")).toBeTruthy();
    expect(screen.getByText("+41 22 000 00 00")).toBeTruthy();
    expect(screen.getByText("Rue du Jardin 3, 1201 Genève")).toBeTruthy();
    expect(screen.getByText(/^First wrote on .*2024.* · 38 since$/)).toBeTruthy();
    expect(screen.getByText("lena@gardenclub.example")).toBeTruthy();
    expect(screen.getAllByText("Priority").length).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: /Save as .vcf/ })).toBeNull();
  });

  it("hands an unknown sender to the contacts app as a .vcf file", async () => {
    show();
    fireEvent.click(await screen.findByRole("button", { name: /Save as .vcf/ }));
    await waitFor(() => expect(calls).toContain("contact_save"));
    expect(invoke).toHaveBeenCalledWith("contact_save", { name: "Lena Okafor", address: "lena@example.net" });
    expect(await screen.findByRole("button", { name: /Saved/ })).toBeTruthy();
  });

  it("opens all their mail from the recent list", async () => {
    const onSearch = vi.fn();
    show(onSearch);
    await screen.findByText("Re: Garden plot schedule");
    fireEvent.click(screen.getByRole("button", { name: "All mail from them" }));
    expect(onSearch).toHaveBeenCalledWith("lena@example.net");
  });
});
