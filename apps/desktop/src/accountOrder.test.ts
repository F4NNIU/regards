// @vitest-environment jsdom
// The accounts' order: where a carried account lands, and the new order shown before the daemon has saved it.
import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const { accountPlaceAt, arranged, forgetPendingOrder, moved, placed, reorderAccounts, settleOrder, usePendingOrder, widened } = await import(
  "./accountOrder"
);

afterEach(() => {
  invoke.mockReset();
  forgetPendingOrder();
});

describe("an order", () => {
  it("arranges what it names, the rest after in their own order", () => {
    expect(arranged(["a", "b", "c", "d"], (id) => id, ["c", "nobody", "a"])).toEqual(["c", "a", "b", "d"]);
    expect(arranged(["a", "b"], (id) => id, null)).toEqual(["a", "b"]);
  });

  it("puts one account before another, or past the last", () => {
    expect(placed(["a", "b", "c"], "a", 2)).toEqual(["b", "a", "c"]);
    expect(placed(["a", "b", "c"], "a", 3)).toEqual(["b", "c", "a"]);
    expect(placed(["a", "b", "c"], "c", 0)).toEqual(["c", "a", "b"]);
  });

  it("is no move where the account already is", () => {
    expect(placed(["a", "b", "c"], "b", 1)).toBeNull();
    expect(placed(["a", "b", "c"], "b", 2)).toBeNull();
    expect(placed(["a", "b", "c"], "nobody", 0)).toBeNull();
    expect(placed(["a", "b", "c"], "b", -1)).toBeNull();
    expect(placed(["a", "b", "c"], "b", 4)).toBeNull();
  });

  it("moves an account one place, but not past either end", () => {
    expect(moved(["a", "b", "c"], "b", -1)).toEqual(["b", "a", "c"]);
    expect(moved(["a", "b", "c"], "b", 1)).toEqual(["a", "c", "b"]);
    expect(moved(["a", "b", "c"], "a", -1)).toBeNull();
    expect(moved(["a", "b", "c"], "c", 1)).toBeNull();
  });

  it("from a list showing some accounts only, moves the one carried and no other", () => {
    // Sent lists a and c (b has no Sent folder): c put before a goes just before it.
    expect(widened(["a", "b", "c"], ["c", "a"], "c")).toEqual(["c", "a", "b"]);
    // a put after c goes just after it.
    expect(widened(["a", "b", "c", "d"], ["c", "a"], "a")).toEqual(["b", "c", "a", "d"]);
    expect(widened(["a", "b"], ["b", "a"], "b")).toEqual(["b", "a"]);
  });
});

const at = (top: number, bottom: number, left = 0, right = 200) => ({ left, right, top, bottom });

describe("where a carried account lands, in a column", () => {
  const groups = [
    { id: "a", box: at(0, 40) },
    { id: "b", box: at(50, 90) },
    { id: "c", box: at(100, 140) },
  ];

  it("is before the first account whose middle is below the pointer, the line between the two", () => {
    expect(accountPlaceAt(groups, "c", 100, 60, "column")).toEqual({ at: 1, line: { left: 0, top: 44, width: 200, height: 2 } });
  });

  it("is clear of the first account's edge above it, and of the last's below it", () => {
    expect(accountPlaceAt(groups, "b", 100, 5, "column")?.line.top).toBe(-5);
    expect(accountPlaceAt(groups, "b", 100, 135, "column")).toEqual({ at: 3, line: { left: 0, top: 143, width: 200, height: 2 } });
  });

  it("is nowhere where it already is", () => {
    expect(accountPlaceAt(groups, "b", 100, 55, "column")).toBeNull();
    expect(accountPlaceAt(groups, "b", 100, 85, "column")).toBeNull();
  });

  it("is nowhere far from the accounts", () => {
    expect(accountPlaceAt(groups, "a", 400, 60, "column")).toBeNull();
    expect(accountPlaceAt(groups, "a", 100, 300, "column")).toBeNull();
  });

  it("is nowhere with one account", () => {
    expect(accountPlaceAt([groups[0]], "a", 100, 60, "column")).toBeNull();
  });
});

describe("where a carried picture lands, in a row that wraps", () => {
  // Three pictures on the first line, one on the next.
  const groups = [
    { id: "a", box: at(0, 30, 0, 30) },
    { id: "b", box: at(0, 30, 40, 70) },
    { id: "c", box: at(0, 30, 80, 110) },
    { id: "d", box: at(40, 70, 0, 30) },
  ];

  it("is before the first picture of the line whose middle is right of the pointer", () => {
    expect(accountPlaceAt(groups, "d", 50, 15, "row")).toEqual({ at: 1, line: { left: 34, top: 0, width: 2, height: 30 } });
  });

  it("is past a line's last picture, on that line", () => {
    expect(accountPlaceAt(groups, "a", 105, 10, "row")).toEqual({ at: 3, line: { left: 113, top: 0, width: 2, height: 30 } });
  });

  it("follows the line the pointer is nearest", () => {
    expect(accountPlaceAt(groups, "a", 40, 60, "row")?.at).toBe(4);
  });
});

describe("a new order", () => {
  it("shows at once, is saved by the daemon, and is done once the daemon lists it", async () => {
    invoke.mockResolvedValue([]);
    const { result } = renderHook(() => usePendingOrder());
    await act(() => reorderAccounts(["b", "a"]));
    expect(invoke).toHaveBeenCalledWith("account_reorder", { ids: ["b", "a"] });
    expect(result.current).toEqual(["b", "a"]);
    // Listed in the old order (a list asked for before the save): still shown in the new one.
    act(() => settleOrder(["a", "b"]));
    expect(result.current).toEqual(["b", "a"]);
    act(() => settleOrder(["b", "a", "c"]));
    expect(result.current).toBeNull();
  });

  it("goes back to the order listed when the daemon cannot save it", async () => {
    invoke.mockRejectedValue("The store is locked.");
    const { result } = renderHook(() => usePendingOrder());
    let failure: unknown = null;
    await act(() => reorderAccounts(["b", "a"]).catch((error: unknown) => void (failure = error)));
    expect(failure).toBe("The store is locked.");
    expect(result.current).toBeNull();
  });

  it("is saved after the one before it, never at the same time", async () => {
    let finish: (value: unknown) => void = () => {};
    invoke.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve))).mockResolvedValue([]);
    const first = reorderAccounts(["b", "a", "c"]);
    const second = reorderAccounts(["c", "b", "a"]);
    await Promise.resolve();
    await Promise.resolve();
    expect(invoke).toHaveBeenCalledTimes(1);
    finish([]);
    await first;
    await second;
    expect(invoke).toHaveBeenLastCalledWith("account_reorder", { ids: ["c", "b", "a"] });
    expect(invoke).toHaveBeenCalledTimes(2);
  });
});
