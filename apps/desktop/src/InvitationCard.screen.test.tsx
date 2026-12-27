// @vitest-environment jsdom
// An invitation over its message: whom its answer goes to, always in full.
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const invitation = {
  method: "request",
  summary: "Planning",
  location: null,
  start: { value: "20261230T100000Z", zone: null, utc: true, all_day: false },
  end: null,
  organizer: { name: "Lena Okafor", address: "lena@example.net" },
  attendees: 3,
  repeats: false,
  me: "sam@example.org",
  status: "needs-action",
  answered: null,
};
vi.mock("@tauri-apps/api/core", () => ({ invoke: () => Promise.resolve(invitation) }));
const { InvitationCard } = await import("./InvitationCard");
afterEach(cleanup);

it("shows the organizer's address", async () => {
  render(<InvitationCard messageId={1} sender="Lena@Example.net" onFailed={() => {}} />);
  expect(await screen.findByText("From Lena Okafor <lena@example.net> · 2 others invited")).toBeTruthy();
  expect(screen.queryByText(/not to the sender/)).toBeNull();
});

it("says when the answer goes to someone other than the sender", async () => {
  render(<InvitationCard messageId={1} sender="calendar@example.org" onFailed={() => {}} />);
  expect(await screen.findByText("Your answer goes to lena@example.net, not to the sender.")).toBeTruthy();
});
