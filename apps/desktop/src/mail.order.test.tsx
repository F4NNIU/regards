// @vitest-environment jsdom
// Every screen's accounts, in the order last chosen: shown at once, before the daemon lists them in it.
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AccountSummary } from "./accounts";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const { useMail } = await import("./mail");
const { forgetPendingOrder, reorderAccounts } = await import("./accountOrder");

afterEach(() => {
  invoke.mockReset();
  forgetPendingOrder();
});

const listed = (ids: string[]) => ids.map((id) => ({ id, email: `${id}@example.org`, display_name: id }) as AccountSummary);

describe("the accounts' order", () => {
  it("is the new one as soon as it is chosen, and stays so once the daemon lists it", async () => {
    let order = ["ada", "bob", "cy"];
    let saved: (value: unknown) => void = () => {};
    invoke.mockImplementation((command: string, args: { ids?: string[] }) => {
      if (command === "account_list") return Promise.resolve(listed(order));
      if (command === "mailbox_list") return Promise.resolve({ mailboxes: [], sync: null });
      if (command === "account_reorder") {
        return new Promise((resolve) => {
          saved = () => {
            order = args.ids ?? order;
            resolve(listed(order));
          };
        });
      }
      return Promise.resolve(undefined);
    });
    const { result } = renderHook(() => useMail());
    const ids = () => (result.current.state === "ready" ? result.current.accounts.map((entry) => entry.account.id) : []);
    await waitFor(() => expect(ids()).toEqual(["ada", "bob", "cy"]));

    let done: Promise<void> = Promise.resolve();
    act(() => {
      done = reorderAccounts(["cy", "ada", "bob"]);
    });
    // Not yet saved: shown in the new order all the same.
    expect(ids()).toEqual(["cy", "ada", "bob"]);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("account_reorder", { ids: ["cy", "ada", "bob"] }));
    expect(ids()).toEqual(["cy", "ada", "bob"]);
    await act(async () => {
      saved(undefined);
      await done;
    });
    expect(ids()).toEqual(["cy", "ada", "bob"]);
  });
});
