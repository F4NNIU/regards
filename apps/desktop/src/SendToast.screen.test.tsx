// @vitest-environment jsdom
// The toast's dismiss timer was keyed on the very countdown it was meant to
// outlive: past zero, `left` kept ticking down, and every change cleared and
// restarted the 1.5 s timer before it could fire. The toast sat on "Sending…"
// for as long as the window stayed open, though the message had long gone.
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Queued } from "./compose";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({ getCurrentWebviewWindow: vi.fn() }));
const { SendToast } = await import("./SendToast");

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const queued = (undo_until: number): Queued => ({ outbox_id: 1, undo_until, send_at: null });

describe("the send toast", () => {
  it("goes away once the countdown is over, even while the clock keeps ticking", () => {
    vi.useFakeTimers();
    const onDone = vi.fn();
    render(<SendToast queued={queued(Date.now() - 5_000)} onUndone={() => {}} onDone={onDone} />);
    // Tick the way the app does: a render between the quarter-second ticks, so
    // the countdown moves under React's feet, for 3 s in all.
    for (let step = 0; step < 12; step += 1) {
      act(() => vi.advanceTimersByTime(250));
    }
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it("stays while the undo window is still open", () => {
    vi.useFakeTimers();
    const onDone = vi.fn();
    render(<SendToast queued={queued(Date.now() + 8_000)} onUndone={() => {}} onDone={onDone} />);
    act(() => vi.advanceTimersByTime(1_000));
    expect(onDone).not.toHaveBeenCalled();
  });
});
