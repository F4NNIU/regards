// @vitest-environment jsdom
// A list scrolled a long way down stays as long when mail comes in.
import { act, renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { MessageSummary } from "./accounts";
import type { Source } from "./mail";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));
let changed: () => void = () => {};
vi.mock("./changes", () => ({
  useChanges: (refresh: () => void) => {
    changed = refresh;
  },
}));
const { useFeed } = await import("./mail");

it("a refresh reads again every page that was fetched, however many", async () => {
  // The daemon's own limits: 50 at a time unless asked for more, 500 at most.
  let all = Array.from({ length: 2_000 }, (_, at) => ({ id: 2_000 - at, listed_at: 2_000 - at, mailbox_id: 1 }) as MessageSummary);
  const source: Source = {
    key: "inbox",
    accountId: "a1",
    mailboxId: 1,
    role: "inbox",
    fetch: async (before, limit) => {
      const rest = before ? all.filter((message) => message.id < before.id) : all;
      const messages = rest.slice(0, Math.min(500, limit ?? 50));
      const last = messages[messages.length - 1];
      return { messages, next: messages.length < rest.length ? { listed_at: last.listed_at, id: last.id } : null } as never;
    },
  };
  const { result } = renderHook(() => useFeed([source]));
  await waitFor(() => expect(result.current.items).toHaveLength(50));
  for (let shown = 100; shown <= 700; shown += 50) {
    act(() => result.current.loadMore());
    await waitFor(() => expect(result.current.items).toHaveLength(shown));
  }
  all = [{ ...all[0], id: 2_001, listed_at: 2_001 }, ...all];
  act(() => changed());
  await waitFor(() => expect(result.current.items[0].id).toBe(2_001));
  expect(result.current.items).toHaveLength(700);
  expect(result.current.more).toBe(true);
  // And goes on from there.
  act(() => result.current.loadMore());
  await waitFor(() => expect(result.current.items).toHaveLength(750));
  expect(new Set(result.current.items.map((item) => item.id)).size).toBe(750);
});
