// @vitest-environment jsdom
// Going to another folder closes the composer as its × does. It used to stay
// over the folder chosen, until closed by hand: the main window had no way to
// close it but unmounting it, which would have lost what was not saved yet.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { createRef, type MutableRefObject } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Draft } from "./compose";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { Composer } = await import("./Composer");
const { newDraft } = await import("./compose");
const { invoke } = await import("@tauri-apps/api/core");
const invoked = vi.mocked(invoke);

const draft: Draft = {
  id: 7,
  account_id: "a1",
  from: { name: "Sam", address: "sam@example.org" },
  identity_id: null,
  to: [{ name: "Lena", address: "lena@example.org" }],
  cc: [],
  bcc: [],
  subject: "Garden plot",
  body: "",
  html: null,
  replying_to: null,
  updated_at: 0,
  sending: false,
  attachments: [],
};

const replies: Record<string, unknown> = {
  draft_create: draft,
  draft_get: draft,
  draft_update: draft,
  draft_delete: { deleted: true, undo: null },
  identity_list: { identities: [] },
  account_list: { accounts: [] },
  signature_list: { signatures: [] },
  template_list: { templates: [] },
};

beforeEach(() => {
  invoked.mockReset();
  invoked.mockImplementation((command: string) =>
    command in replies ? Promise.resolve(replies[command]) : Promise.reject(new Error(`not here: ${command}`)),
  );
  document.elementFromPoint ??= () => null;
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
});

afterEach(cleanup);

type CloseRef = MutableRefObject<(() => Promise<void>) | null>;

const composer = (closeRef: CloseRef, onClose: () => void) => (
  <Composer
    draftId={draft.id}
    mode="full"
    closeRef={closeRef}
    onClose={onClose}
    onQueued={() => {}}
    pickSendTime={() => Promise.resolve(null)}
    pickReminder={() => Promise.resolve(null)}
  />
);

const open = async () => {
  const closeRef = createRef<(() => Promise<void>) | null>() as CloseRef;
  const onClose = vi.fn();
  render(composer(closeRef, onClose));
  await screen.findByDisplayValue("Garden plot");
  return { closeRef, onClose };
};

const calls = (command: string) => invoked.mock.calls.filter(([name]) => name === command);

describe("closing the composer from the main window", () => {
  it("saves what was just written, then closes", async () => {
    const { closeRef, onClose } = await open();
    fireEvent.change(screen.getByLabelText("Subject"), { target: { value: "Garden plot, Saturday" } });
    expect(closeRef.current).toBeTypeOf("function");
    await act(() => closeRef.current!());
    expect(calls("draft_update").at(-1)?.[1]).toMatchObject({ draft: { id: 7, subject: "Garden plot, Saturday" } });
    expect(calls("draft_delete")).toHaveLength(0);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("lets a message started here go when nothing was written in it", async () => {
    await newDraft("a1");
    const { closeRef, onClose } = await open();
    await act(() => closeRef.current!());
    expect(calls("draft_delete")).toEqual([["draft_delete", { id: 7 }]]);
    expect(calls("draft_update")).toHaveLength(0);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  // It was deleted: started here, written in and closed, then opened again
  // from Drafts and left as it was (going on to the next draft, say), it was
  // still taken for one just started.
  it("keeps a message started here once something was written in it, opened again later", async () => {
    await newDraft("a1");
    const first = await open();
    fireEvent.change(screen.getByLabelText("Subject"), { target: { value: "Garden plot, Saturday" } });
    await act(() => first.closeRef.current!());
    cleanup();
    const again = await open();
    await act(() => again.closeRef.current!());
    expect(calls("draft_delete")).toHaveLength(0);
    expect(again.onClose).toHaveBeenCalledTimes(1);
  });

  // The close handed over came a moment after the draft showed: until then
  // it was one that knew no draft, and the empty draft stayed in Drafts.
  it("lets it go when closed the moment it shows", async () => {
    await newDraft("a1");
    const closeRef: CloseRef = { current: null };
    const onClose = vi.fn();
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    // Without act, which runs every effect before the test goes on.
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", false);
    try {
      const closed = new Promise<void>((resolve, reject) => {
        const shown = new MutationObserver(() => {
          if (![...host.querySelectorAll("input")].some((input) => input.value === draft.subject)) return;
          shown.disconnect();
          closeRef.current!().then(resolve, reject);
        });
        shown.observe(host, { childList: true, subtree: true, attributes: true });
      });
      root.render(composer(closeRef, onClose));
      await closed;
      expect(calls("draft_delete")).toEqual([["draft_delete", { id: 7 }]]);
      expect(onClose).toHaveBeenCalledTimes(1);
    } finally {
      root.unmount();
      host.remove();
      vi.unstubAllGlobals();
    }
  });

  describe("before the draft has loaded", () => {
    const closeEarly = async () => {
      invoked.mockImplementation((command: string) =>
        command === "draft_get" || !(command in replies) ? new Promise(() => {}) : Promise.resolve(replies[command]),
      );
      const closeRef: CloseRef = { current: null };
      const onClose = vi.fn();
      render(composer(closeRef, onClose));
      await act(() => closeRef.current!());
      expect(onClose).toHaveBeenCalledTimes(1);
    };

    it("lets a message started here go", async () => {
      await newDraft("a1");
      await closeEarly();
      expect(calls("draft_delete")).toEqual([["draft_delete", { id: 7 }]]);
    });

    it("keeps a draft opened from Drafts", async () => {
      await closeEarly();
      expect(calls("draft_delete")).toHaveLength(0);
    });
  });

  it("is no longer offered once the composer is gone", async () => {
    const { closeRef } = await open();
    cleanup();
    expect(closeRef.current).toBeNull();
  });
});
