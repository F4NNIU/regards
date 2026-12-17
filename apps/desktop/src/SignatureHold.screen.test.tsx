// @vitest-environment jsdom
// A signature an agent suggests (ADR-0021, amended): a card that waits, shown
// beside what each address adds now, which the person may edit first.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Hold, SignatureSuggestion } from "./agents";
import type { Identity } from "./identities";
import type { Signature } from "./signatures";

let holds: Hold[] = [];
let signatures: Signature[] = [];
let identities: Identity[] = [];
const invoke = vi.fn((command: string, args?: Record<string, unknown>): Promise<unknown> => {
  if (command === "hold_list") return Promise.resolve({ holds });
  if (command === "signature_list") return Promise.resolve({ signatures });
  if (command === "identity_list") return Promise.resolve({ identities: identities.filter((identity) => identity.account_id === args?.accountId) });
  if (command === "hold_approve") return Promise.resolve({ ...holds[0], status: "approved", decided_at: 0 });
  return Promise.resolve(null);
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, convertFileSrc: (path: string) => path }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
const { AgentHolds } = await import("./AgentHolds");
const { heldSignature, signatureReach } = await import("./SignatureHold");

// jsdom has no layout, so nothing to scroll.
Element.prototype.scrollIntoView = () => {};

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

const suggests = (description: string, params: SignatureSuggestion): Hold => ({
  id: 11,
  created_at: Date.now() - 60_000,
  expires_at: Date.now() + 60 * 60_000,
  session: "mcp-1",
  client: "mcp",
  account_id: "a1",
  method: "signature.suggest",
  params,
  description,
  reason: "signature",
  draft_id: null,
  status: "pending",
  decided_at: null,
  result: null,
  error: null,
});

const LUMEN: SignatureSuggestion = {
  action: "save",
  name: "Lumen",
  body: "Sam Rivera · Lumen Access",
  html: '<p><strong>Sam Rivera</strong> · <a href="https://lumen.example">Lumen Access</a></p>',
  default_for: ["sam@home.example"],
  account_id: "a1",
};

const ACCOUNTS = [
  { id: "a1", email: "sam@home.example" },
  { id: "a2", email: "ada@example.org" },
];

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

describe("a signature an agent suggests", () => {
  it("is read from a signature hold only", () => {
    expect(heldSignature(suggests("New signature “Lumen”", LUMEN))).toEqual(LUMEN);
    expect(heldSignature({ ...suggests("x", LUMEN), reason: "voice" })).toBeNull();
  });

  it("says where its links go and how many pictures it has", () => {
    expect(
      signatureReach(
        '<p><a href="https://lumen.example/a">site</a> <a href="mailto:hello@lumen.example?subject=Hi">mail</a><img src="data:image/png;base64,AA=="></p>',
      ),
    ).toEqual({ hosts: ["lumen.example", "hello@lumen.example"], pictures: 1 });
  });

  it("shows which address would add it, in place of what it adds now", async () => {
    holds = [suggests("New signature “Lumen”, the default for sam@home.example", LUMEN)];
    render(<AgentHolds accounts={ACCOUNTS} />);
    await screen.findByText("New signature “Lumen”, the default for sam@home.example");
    expect(await screen.findByText("sam@home.example will add it")).toBeTruthy();
    expect(await screen.findByText("in place of “Short”")).toBeTruthy();
    expect(screen.getByText(/Its links go to lumen\.example\./)).toBeTruthy();
    expect(screen.getByText("Nothing changes until you approve.")).toBeTruthy();
  });

  it("is approved as the person edited it, with addresses in any account", async () => {
    holds = [suggests("New signature “Lumen”, the default for sam@home.example", LUMEN)];
    render(<AgentHolds accounts={ACCOUNTS} />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Name" }), { target: { value: "Lumen Access" } });
    // Another account's address: they no longer share one, so the daemon finds each.
    fireEvent.click(await screen.findByRole("checkbox", { name: "ada@example.org" }));
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("hold_approve", expect.anything()));
    const sent = invoke.mock.calls.find(([command]) => command === "hold_approve")?.[1] as {
      id: number;
      signature: SignatureSuggestion;
    };
    expect(sent.id).toBe(11);
    expect(sent.signature).toMatchObject({
      action: "save",
      name: "Lumen Access",
      default_for: ["sam@home.example", "ada@example.org"],
    });
    expect(sent.signature.account_id).toBeUndefined();
  });

  it("keeps the addresses' account when they share one", async () => {
    holds = [suggests("New signature “Lumen”, the default for sam@home.example", LUMEN)];
    render(<AgentHolds accounts={ACCOUNTS} />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.click(await screen.findByRole("checkbox", { name: "sam@home.example" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "ada@example.org" }));
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("hold_approve", expect.anything()));
    const sent = invoke.mock.calls.find(([command]) => command === "hold_approve")?.[1] as { signature: SignatureSuggestion };
    expect(sent.signature).toMatchObject({ default_for: ["ada@example.org"], account_id: "a2" });
  });

  it("asks to delete one with a red Delete, saying who adds it", async () => {
    holds = [suggests("Delete your signature “Studio”", { action: "remove", id: 2 })];
    render(<AgentHolds accounts={ACCOUNTS} />);
    expect(await screen.findByText("sam@studio.example adds it, and will add none")).toBeTruthy();
    const remove = screen.getByRole("button", { name: "Delete" });
    expect(remove.className).toContain("danger-fill");
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
    fireEvent.click(remove);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("hold_approve", { id: 11 }));
  });
});
