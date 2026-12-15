// @vitest-environment jsdom
// Settings › Agents: an agent asks for access, and the person opens accounts or declines.
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccessRequest } from "./agents";

let requests: AccessRequest[] = [];
const invoke = vi.fn((command: string, args?: Record<string, unknown>) => {
  if (command === "access_requests") return Promise.resolve({ requests });
  const request = requests.find((one) => one.id === args?.id);
  if (command === "access_grant") return Promise.resolve({ ...request, status: "granted", granted: args?.accountIds });
  if (command === "access_decline") return Promise.resolve({ ...request, status: "declined" });
  return Promise.resolve(null);
});
vi.mock("@tauri-apps/api/core", () => ({ invoke, convertFileSrc: (path: string) => path }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
const { AccessRequests } = await import("./AccessRequests");

const asked = (fields: Partial<AccessRequest> = {}): AccessRequest => ({
  id: 5,
  created_at: Date.now() - 60_000,
  expires_at: Date.now() + 23 * 3_600_000,
  client: "mcp",
  app: "Claude Code",
  level: "triage",
  address: "hello@example.test",
  account_id: "a1",
  reason: "Five drafts for the newsletter",
  status: "pending",
  decided_at: null,
  granted: [],
  ...fields,
});

const accounts = [
  { id: "a1", email: "hello@example.test", agent_access: "off" as const },
  { id: "a2", email: "bo@example.test", agent_access: "send" as const },
];

beforeEach(() => {
  requests = [];
  invoke.mockClear();
});
afterEach(cleanup);

describe("an agent asking for access", () => {
  it("names who asks and why, opens the account it named, and says it is done", async () => {
    requests = [asked()];
    const granted = vi.fn();
    render(<AccessRequests accounts={accounts} confirm={() => Promise.resolve(true)} onGranted={granted} />);
    expect(await screen.findByText("Claude Code asks for access")).toBeTruthy();
    expect(screen.getByText("Five drafts for the newsletter")).toBeTruthy();
    const ada = screen.getByRole("switch", { name: "Open hello@example.test to agents" });
    expect(ada.getAttribute("aria-checked")).toBe("true");
    // Already at Send: nothing to open there.
    expect(screen.queryByRole("switch", { name: "Open bo@example.test to agents" })).toBeNull();
    expect(screen.getByText("Already open")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Allow" }));
    await screen.findByText("hello@example.test: open to agents at Triage.");
    expect(invoke).toHaveBeenCalledWith("access_grant", { id: 5, accountIds: ["a1"], level: "triage" });
    expect(granted).toHaveBeenCalledWith(["a1"], "triage");
  });

  it("opens nothing until an account is chosen, when it named none here", async () => {
    requests = [asked({ address: "nobody@example.test", account_id: null, app: null })];
    render(<AccessRequests accounts={accounts} confirm={() => Promise.resolve(true)} />);
    expect(await screen.findByText("An agent asks for access")).toBeTruthy();
    expect(screen.getByText("It named nobody@example.test, which is not one of your accounts.")).toBeTruthy();
    const allow = screen.getByRole("button", { name: "Allow" }) as HTMLButtonElement;
    expect(allow.disabled).toBe(true);
    fireEvent.click(screen.getByRole("switch", { name: "Open hello@example.test to agents" }));
    expect(allow.disabled).toBe(false);
  });

  it("asks before letting agents send, and opens nothing if the person says no", async () => {
    requests = [asked({ level: "send" })];
    const confirm = vi.fn(() => Promise.resolve(false));
    render(<AccessRequests accounts={accounts} confirm={confirm} />);
    fireEvent.click(await screen.findByRole("button", { name: "Allow" }));
    await waitFor(() => expect(confirm).toHaveBeenCalled());
    expect(invoke).not.toHaveBeenCalledWith("access_grant", expect.anything());
  });

  it("declines", async () => {
    requests = [asked()];
    render(<AccessRequests accounts={accounts} confirm={() => Promise.resolve(true)} />);
    fireEvent.click(await screen.findByRole("button", { name: "Decline" }));
    await screen.findByText("Declined: no account was opened.");
    expect(invoke).toHaveBeenCalledWith("access_decline", { id: 5 });
  });

  it("shows nothing while nothing waits", async () => {
    const { container } = render(<AccessRequests accounts={accounts} confirm={() => Promise.resolve(true)} />);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("access_requests"));
    expect(container.innerHTML).toBe("");
  });
});
