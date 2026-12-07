// @vitest-environment jsdom
// The send toast counts down, says "Sending…", then goes away by itself. It
// used to stay on "Sending…" for good: its closing timer was started again
// with every second the countdown went on below zero, so it never ran out.
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { SendToast } = await import("./SendToast");

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-12-07T10:00:00Z"));
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

/** Time going by as on screen: the toast is drawn again at each of its ticks. */
const pass = (ms: number) => {
  for (let gone = 0; gone < ms; gone += 250) act(() => vi.advanceTimersByTime(Math.min(250, ms - gone)));
};

describe("the send toast", () => {
  it("goes away a moment after the undo window is over", () => {
    const onDone = vi.fn();
    const undoUntil = Date.now() + 3_000;
    render(<SendToast queued={{ outbox_id: 1, undo_until: undoUntil, send_at: null }} onDone={onDone} onUndone={() => {}} />);
    expect(screen.getByText("Sending in 3 s")).toBeTruthy();

    pass(3_250);
    expect(screen.getByText("Sending…")).toBeTruthy();
    expect(onDone).not.toHaveBeenCalled();

    pass(1_500);
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it("goes away even when it is drawn again while saying Sending…", () => {
    const onDone = vi.fn();
    const queued = { outbox_id: 1, undo_until: Date.now() + 1_000, send_at: null };
    const { rerender } = render(<SendToast queued={queued} onDone={onDone} onUndone={() => {}} />);
    pass(1_250);
    // The window behind it changes and draws the toast again, more than once.
    rerender(<SendToast queued={queued} onDone={onDone} onUndone={() => {}} />);
    pass(750);
    rerender(<SendToast queued={queued} onDone={onDone} onUndone={() => {}} />);
    pass(750);
    expect(onDone).toHaveBeenCalledTimes(1);
  });
});
