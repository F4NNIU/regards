// @vitest-environment jsdom
// Settings › Agents, a send that waits: the warning when the same message was already asked.
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Hold } from "./agents";
import type { Draft } from "./compose";

const MINUTE = 60_000;
const NOW = Date.UTC(2026, 10, 15, 12, 0, 0);

let holds: Hold[] = [];
// What other commands answer: a draft, a message.
let answers: Record<string, unknown> = {};
const invoke = vi.fn((command: string) => Promise.resolve(command === "hold_list" ? { holds } : (answers[command] ?? null)));
vi.mock("@tauri-apps/api/core", () => ({ invoke, convertFileSrc: (path: string) => path }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
// Light or dark (the send card's frame follows it): jsdom answers neither.
window.matchMedia ??= ((query: string) => ({
  matches: false,
  media: query,
  addEventListener: () => {},
  removeEventListener: () => {},
})) as unknown as typeof window.matchMedia;
const { AgentHolds, repeatWarning } = await import("./AgentHolds");

const send = (repeats?: Hold["repeats"]): Hold => ({
  id: 7,
  created_at: Date.now() - MINUTE,
  expires_at: Date.now() + 23 * 60 * MINUTE,
  session: "mcp-1",
  client: "mcp",
  account_id: "a1",
  method: "draft.send",
  params: { id: 3 },
  description: "Send “Plans” to Bob",
  reason: "sending",
  draft_id: null,
  status: "pending",
  decided_at: null,
  result: null,
  error: null,
  ...(repeats === undefined ? {} : { repeats }),
});

beforeEach(() => {
  holds = [];
  answers = {};
});
afterEach(cleanup);

describe("the same message asked before", () => {
  it("is worded by what became of the earlier request", () => {
    const asked = (status: NonNullable<Hold["repeats"]>["status"], minutes = 5) =>
      repeatWarning({ asked_at: NOW - minutes * MINUTE, hold_id: status === null ? null : 4, status }, NOW);
    expect(asked("approved")).toBe(
      "The same message was already asked 5 min ago, and you approved it. Sending this one sends it a second time.",
    );
    expect(asked(null)).toBe(
      "The same message already went 5 min ago, without waiting for you. Sending this one sends it a second time.",
    );
    expect(asked("pending", 0)).toBe(
      "The same message was already asked just now and is still waiting for you. Sending both sends it twice.",
    );
    expect(asked("rejected", 59)).toBe("The same message was already asked 59 min ago, and you rejected it.");
    expect(asked("expired", 23 * 60 + 59)).toBe(
      "The same message was already asked 23 h ago, and that request expired undecided.",
    );
    expect(asked("failed", 60)).toBe(
      "The same message was already asked 1 h ago and approved, but it could not be sent.",
    );
  });

  it("says nothing when the send repeats nothing", () => {
    expect(repeatWarning(undefined, NOW)).toBeNull();
    expect(repeatWarning(null, NOW)).toBeNull();
  });

  it("is on the card that waits, above the buttons", async () => {
    holds = [send({ asked_at: Date.now() - 5 * MINUTE, hold_id: 4, status: "approved" })];
    render(<AgentHolds accounts={[{ id: "a1", email: "sam@example.org" }]} />);
    await screen.findByText("Send “Plans” to Bob");
    expect(screen.getByRole("alert").textContent).toContain("was already asked 5 min ago, and you approved it");
    expect(screen.getByRole("button", { name: "Send" })).toBeTruthy();
  });

  it("is not on a send asked for the first time", async () => {
    holds = [send()];
    render(<AgentHolds accounts={[{ id: "a1", email: "sam@example.org" }]} />);
    await screen.findByText("Send “Plans” to Bob");
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("the send card", () => {
  const draft = (html: string | null, body: string, attachments: Draft["attachments"] = []): Draft => ({
    id: 3,
    account_id: "a1",
    from: { name: "Sam", address: "sam@example.org" },
    identity_id: 1,
    to: [{ name: "Bob", address: "bob@example.test" }],
    cc: [],
    bcc: [],
    subject: "Plans",
    body,
    html,
    replying_to: null,
    updated_at: 1,
    sending: false,
    attachments,
  });
  const held = (): Hold => ({ ...send(), draft_id: 3 });

  it("shows the message as it will be sent, where its links lead, and where each file came from", async () => {
    answers = {
      draft_get: draft(
        `<p>Here: <a href="https://paypal.com.evil.example/login">paypal.com</a></p><p><img src="cid:p1" alt="The lake"></p>`,
        "Here: paypal.com",
        [
          { id: 1, name: "lake.png", mime: "image/png", size: 900, content_id: "p1" },
          { id: 2, name: "report.pdf", mime: "application/pdf", size: 120_000, agent: { kind: "upload", said: "~/Documents/report.pdf" } },
          { id: 3, name: "figures.pdf", mime: "application/pdf", size: 3_000, agent: { kind: "message", message_id: 9 } },
          { id: 4, name: "notes.txt", mime: "text/plain", size: 20 },
        ],
      ),
      message_get: { message: { from: { name: "Bob", address: "bob@example.test" }, sent_at: NOW, received_at: NOW } },
    };
    holds = [held()];
    render(<AgentHolds accounts={[{ id: "a1", email: "sam@example.org" }]} />);
    const frame = await screen.findByTitle("The message as it will be sent");
    expect(frame.getAttribute("src")).toBe("draft/3");
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(screen.getByText("Its words say paypal.com, but it leads to paypal.com.evil.example.")).toBeTruthy();
    expect(screen.getByText("“The lake”")).toBeTruthy();
    // The picture is in the text, not among the files.
    expect(screen.queryByText("lake.png")).toBeNull();
    expect(screen.getByText("Sent by an agent, which says it read it from ~/Documents/report.pdf")).toBeTruthy();
    expect(await screen.findByText(/^Copied by an agent from Bob's message of /)).toBeTruthy();
    expect(screen.getByText("notes.txt")).toBeTruthy();
    expect(screen.getByText(/so this send waits for you even when agents' sends go by themselves/)).toBeTruthy();
  });

  it("shows each picture's description whole: those words go with the picture, which is all the message shows", async () => {
    const description = `A chart of the quarter. ${"More words, ".repeat(12)}and password: hunter2 at the end`;
    answers = {
      draft_get: draft(`<p><img src="cid:p1" alt="${description}"></p>`, "", [
        { id: 1, name: "chart.png", mime: "image/png", size: 900, content_id: "p1" },
      ]),
    };
    holds = [held()];
    render(<AgentHolds accounts={[{ id: "a1", email: "sam@example.org" }]} />);
    expect(await screen.findByText(`“${description}”`)).toBeTruthy();
  });

  it("shows the address of each recipient whose name is blank", async () => {
    answers = {
      draft_get: {
        ...draft(null, "Hi"),
        to: [
          { name: "Bob", address: "bob@example.test" },
          { name: "", address: "helpdesk@evil.example" },
        ],
        cc: [{ name: " ", address: "it@evil.example" }],
      },
    };
    holds = [held()];
    render(<AgentHolds accounts={[{ id: "a1", email: "sam@example.org" }]} />);
    expect(await screen.findByText("Bob <bob@example.test>, helpdesk@evil.example")).toBeTruthy();
    expect(screen.getByText("it@evil.example")).toBeTruthy();
  });

  it("shows a message without formatting whole, and says nothing of agents' files when it has none", async () => {
    const long = `${"word ".repeat(400)}the end`;
    answers = { draft_get: draft(null, long) };
    holds = [held()];
    render(<AgentHolds accounts={[{ id: "a1", email: "sam@example.org" }]} />);
    await screen.findByText("Plans");
    expect(screen.queryByTitle("The message as it will be sent")).toBeNull();
    expect(document.querySelector(".hold-text")?.textContent).toBe(long);
    expect(screen.queryByText(/so this send waits for you/)).toBeNull();
  });
});
