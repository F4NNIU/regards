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

type CloseRef = MutableRefObject<(() => Promise<boolean>) | null>;
type SaveRef = MutableRefObject<(() => Promise<boolean>) | null>;

const composer = (closeRef: CloseRef, onClose: () => void, saveRef?: SaveRef) => (
  <Composer
    draftId={draft.id}
    mode="full"
    closeRef={closeRef}
    saveRef={saveRef}
    onClose={onClose}
    onQueued={() => {}}
    pickSendTime={() => Promise.resolve(null)}
    pickReminder={() => Promise.resolve(null)}
  />
);

const open = async () => {
  const closeRef = createRef<(() => Promise<boolean>) | null>() as CloseRef;
  const saveRef: SaveRef = { current: null };
  const onClose = vi.fn();
  render(composer(closeRef, onClose, saveRef));
  await screen.findByDisplayValue("Garden plot");
  return { closeRef, saveRef, onClose };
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
      const closed = new Promise<boolean>((resolve, reject) => {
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

  describe("when what was written cannot be saved", () => {
    const failing = async () => {
      const opened = await open();
      invoked.mockImplementation((command: string) =>
        command === "draft_update"
          ? Promise.reject("too many recipients")
          : command in replies
            ? Promise.resolve(replies[command])
            : Promise.reject(new Error(`not here: ${command}`)),
      );
      fireEvent.change(screen.getByLabelText("Subject"), { target: { value: "Garden plot, Saturday" } });
      return opened;
    };

    it("stays open, with what was written, and says why", async () => {
      const { closeRef, onClose } = await failing();
      let closed: boolean | undefined;
      await act(async () => {
        closed = await closeRef.current!();
      });
      expect(closed).toBe(false);
      expect(onClose).not.toHaveBeenCalled();
      expect(screen.getByDisplayValue("Garden plot, Saturday")).toBeTruthy();
      expect(screen.getByRole("alert").textContent).toContain("too many recipients");
    });

    it("closes once it can be saved again", async () => {
      const { closeRef, onClose } = await failing();
      await act(() => closeRef.current!());
      invoked.mockImplementation((command: string) => Promise.resolve(replies[command]));
      await act(() => closeRef.current!());
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(calls("draft_update").at(-1)?.[1]).toMatchObject({ draft: { subject: "Garden plot, Saturday" } });
    });

    it("closes without saving when the person says so, its own window too", async () => {
      const { closeRef, saveRef, onClose } = await failing();
      expect(await act(() => saveRef.current!())).toBe(false);
      await act(() => closeRef.current!());
      fireEvent.click(screen.getByRole("button", { name: "Close without saving" }));
      expect(onClose).toHaveBeenCalledTimes(1);
      // The window asks once more as it closes: nothing holds it back now.
      expect(await act(() => saveRef.current!())).toBe(true);
    });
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
