// @vitest-environment jsdom
// Settings › Signatures: each account's addresses with the signature each adds, then every signature.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountSummary } from "./accounts";
import type { Identity } from "./identities";
import type { Signature } from "./signatures";

let signatures: Signature[] = [];
let identities: Identity[] = [];
const invoke = vi.fn((command: string, args?: Record<string, unknown>): Promise<unknown> => {
  if (command === "signature_list") return Promise.resolve({ signatures });
  if (command === "identity_list") return Promise.resolve({ identities: identities.filter((identity) => identity.account_id === args?.accountId) });
  if (command === "signature_save") {
    const sent = args?.signature as Signature;
    return Promise.resolve({ ...sent, id: sent.id ?? 9, updated_at: 0 });
  }
  return Promise.resolve(null);
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, convertFileSrc: (path: string) => path }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
const { SignaturesPage } = await import("./SignaturesPage");

// jsdom has no layout, so nothing to scroll.
Element.prototype.scrollIntoView = () => {};

const account = (id: string, display_name: string, email: string) => ({ id, display_name, email }) as AccountSummary;
const address = (id: number, account_id: string, email: string, signature_id: number | null): Identity => ({
  id,
  account_id,
  name: "Sam Rivera",
  email,
  signature_id,
  signature: "",
  voice: "",
  voice_on: false,
  is_default: id === 1,
});
const ACCOUNTS = [account("a1", "Sam", "sam@home.example"), account("a2", "Ada", "ada@example.org")];

beforeEach(() => {
  invoke.mockClear();
  signatures = [
    { id: 1, name: "Short", body: "Sam", updated_at: 0 },
    { id: 2, name: "Studio", body: "Sam Rivera\nStudio Kiln", updated_at: 0 },
  ];
  identities = [
    address(1, "a1", "sam@home.example", 1),
    address(2, "a1", "sam@studio.example", 2),
    address(3, "a2", "ada@example.org", null),
  ];
});
afterEach(cleanup);

const page = () => render(<SignaturesPage accounts={ACCOUNTS} confirm={() => Promise.resolve(true)} />);
const choice = (email: string) => screen.findByRole("combobox", { name: `Default signature for ${email}` });

describe("Settings › Signatures", () => {
  it("shows each account with its addresses and the signature each adds, then every signature on one line", async () => {
    page();
    const sam = await screen.findByRole("region", { name: "sam@home.example" });
    expect((await within(sam).findByRole("combobox", { name: "Default signature for sam@home.example" })).textContent).toBe("Short");
    expect(within(sam).getByRole("combobox", { name: "Default signature for sam@studio.example" }).textContent).toBe("Studio");
    const ada = screen.getByRole("region", { name: "ada@example.org" });
    expect(within(ada).getByRole("combobox", { name: "Default signature for ada@example.org" }).textContent).toBe("No signature");
    const all = screen.getByRole("region", { name: "All signatures" });
    expect(within(all).getByRole("button", { name: /^Studio/ }).textContent).toContain("Sam Rivera · Studio Kiln");
  });

  it("gives an address another signature from its list", async () => {
    page();
    fireEvent.click(await choice("ada@example.org"));
    fireEvent.click(screen.getByRole("option", { name: "Studio" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("identity_set_signature", { id: 3, signatureId: 2 }));
  });

  it("writes a new signature from an address's list, with that address ticked", async () => {
    page();
    fireEvent.click(await choice("ada@example.org"));
    fireEvent.click(screen.getByRole("option", { name: "New signature…" }));
    expect(screen.getByRole("checkbox", { name: /ada@example\.org/ })).toHaveProperty("checked", true);
    expect(screen.getByRole("checkbox", { name: /sam@home\.example/ })).toHaveProperty("checked", false);
  });

  it("saves the addresses a signature's editor ticks, and only those that changed", async () => {
    page();
    fireEvent.click(await screen.findByRole("button", { name: /^Studio/ }));
    expect(screen.getByRole("checkbox", { name: /sam@studio\.example/ })).toHaveProperty("checked", true);
    // Ada has none, Sam's home address has another: both say so until ticked.
    expect(screen.getByRole("checkbox", { name: /sam@home\.example/ }).parentElement?.textContent).toContain("has another");
    fireEvent.click(screen.getByRole("checkbox", { name: /ada@example\.org/ }));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("identity_set_signature", { id: 3, signatureId: 2 }));
    expect(invoke).toHaveBeenCalledWith("signature_save", expect.objectContaining({ signature: expect.objectContaining({ id: 2, name: "Studio" }) }));
    expect(invoke.mock.calls.filter(([command]) => command === "identity_set_signature")).toHaveLength(1);
  });
});
