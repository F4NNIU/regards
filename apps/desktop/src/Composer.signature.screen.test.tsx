// @vitest-environment jsdom
// A draft that holds a formatted signature's text alone (an agent's, made
// before drafts got the signature whole) showed those lines while the menu
// ticked the signature; choosing it again added the formatted one below them.
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { createRef, type MutableRefObject } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Draft } from "./compose";
import type { Signature } from "./signatures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(() => Promise.resolve(() => {})) }));
const { Composer } = await import("./Composer");
const { newDraft } = await import("./compose");
const { invoke } = await import("@tauri-apps/api/core");
const invoked = vi.mocked(invoke);

const LOGO = "iVBORw0KGgo=";
const card = (src: string) =>
  `<table border="0" cellpadding="0" cellspacing="0"><tbody><tr><td><img src="${src}" alt="Logo" width="48" height="48"></td>` +
  `<td><p><strong>Sam Rivera</strong><br>Garden club</p></td></tr></tbody></table>`;
const signature: Signature = { id: 3, name: "Card", body: "Sam Rivera\nGarden club", html: card(`data:image/png;base64,${LOGO}`), updated_at: 0 };

const draft: Draft = {
  id: 7,
  account_id: "a1",
  from: { name: "Sam", address: "sam@example.org" },
  identity_id: null,
  to: [{ name: "Lena", address: "lena@example.org" }],
  cc: [],
  bcc: [],
  subject: "Garden plot",
  // As an agent's draft came: what it wrote, then the signature's text.
  body: "Hello Lena,\n\nThe plot is yours.\n\nSam Rivera\nGarden club",
  html: null,
  replying_to: null,
  updated_at: 0,
  sending: false,
  attachments: [],
};

let replies: Record<string, unknown> = {};
/** How the next picture attached goes: refused once, if asked. */
let refuseNextPicture = false;

beforeEach(() => {
  refuseNextPicture = false;
  replies = {
    draft_get: draft,
    draft_update: draft,
    draft_attach_image: { content_id: "c1@regards", draft },
    draft_images: { images: [] },
    identity_list: { identities: [] },
    account_list: { accounts: [] },
    signature_list: { signatures: [signature] },
    template_list: { templates: [] },
  };
  invoked.mockReset();
  invoked.mockImplementation((command: string) => {
    if (command === "draft_attach_image" && refuseNextPicture) {
      refuseNextPicture = false;
      return Promise.reject(new Error("the image could not be kept"));
    }
    return command in replies ? Promise.resolve(replies[command]) : Promise.reject(new Error(`not here: ${command}`));
  });
  document.elementFromPoint ??= () => null;
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
});

afterEach(cleanup);

const open = async () => {
  const closeRef = createRef<(() => Promise<boolean>) | null>() as MutableRefObject<(() => Promise<boolean>) | null>;
  render(
    <Composer
      draftId={draft.id}
      mode="full"
      closeRef={closeRef}
      onClose={() => {}}
      onQueued={() => {}}
      pickSendTime={() => Promise.resolve(null)}
      pickReminder={() => Promise.resolve(null)}
    />,
  );
  await screen.findByDisplayValue("Garden plot");
  return closeRef;
};

const calls = (command: string) => invoked.mock.calls.filter(([name]) => name === command);
/** The HTML kept when the composer closed. */
const keptHtml = async (closeRef: MutableRefObject<(() => Promise<boolean>) | null>) => {
  await act(() => closeRef.current!());
  return (calls("draft_update").at(-1)?.[1] as { draft: { html: string } } | undefined)?.draft.html ?? null;
};
const times = (text: string, part: string) => text.split(part).length - 1;

describe("a draft holding a formatted signature's text alone", () => {
  it("shows the signature formatted, its pictures attached, and keeps it so", async () => {
    const closeRef = await open();
    await waitFor(() => expect(calls("draft_attach_image")).toHaveLength(1));
    expect(calls("draft_attach_image")[0][1]).toMatchObject({ draftId: 7, mime: "image/png", data: LOGO });
    await waitFor(() => expect(document.querySelector("[contenteditable] img[data-cid]")).not.toBeNull());
    const html = (await keptHtml(closeRef)) ?? "";
    expect(html).toContain('src="cid:c1@regards"');
    expect(times(html, "Sam Rivera")).toBe(1);
    expect(html).not.toContain("<p>Sam Rivera<br>Garden club</p>");
    expect(screen.getByRole("button", { name: "Signature" }).textContent).toContain("Card");
  });

  it("chosen again, takes the text's place instead of going below it", async () => {
    // The pictures could not be attached on opening: the text alone is still there.
    refuseNextPicture = true;
    const closeRef = await open();
    await screen.findByText(/the image could not be kept/);
    fireEvent.click(screen.getByRole("button", { name: "Signature" }));
    fireEvent.click(await screen.findByRole("option", { name: /Card/ }));
    await waitFor(() => expect(document.querySelector("[contenteditable] img[data-cid]")).not.toBeNull());
    const html = (await keptHtml(closeRef)) ?? "";
    expect(html).toContain('src="cid:c1@regards"');
    expect(times(html, "Sam Rivera")).toBe(1);
  });
});

describe("changing the signature", () => {
  it("keeps what is typed while its pictures are attached", async () => {
    refuseNextPicture = true;
    const closeRef = await open();
    await screen.findByText(/the image could not be kept/);
    let attach: (value: unknown) => void = () => {};
    replies.draft_attach_image = new Promise((resolve) => {
      attach = resolve;
    });
    fireEvent.click(screen.getByRole("button", { name: "Signature" }));
    fireEvent.click(await screen.findByRole("option", { name: /Card/ }));
    await waitFor(() => expect(calls("draft_attach_image")).toHaveLength(2));
    fireEvent.change(screen.getByDisplayValue("Garden plot"), { target: { value: "Garden plot, in May" } });
    await act(async () => attach({ content_id: "c1@regards", draft }));
    await waitFor(() => expect(document.querySelector("[contenteditable] img[data-cid]")).not.toBeNull());
    expect(screen.getByDisplayValue("Garden plot, in May")).toBeTruthy();
    expect(times((await keptHtml(closeRef)) ?? "", "Sam Rivera")).toBe(1);
  });
});

describe("a draft holding a formatted signature whole", () => {
  // As the daemon makes them: the signature formatted, its picture one of the draft's own.
  const whole: Draft = { ...draft, html: `<p>Hello Lena,</p><p>The plot is yours.</p>${card("cid:sig1@regards")}` };

  it.each([
    ["opened from Drafts", false],
    ["just started here", true],
  ])("is left as it is, %s: nothing attached again, nothing added", async (_, started) => {
    replies.draft_get = whole;
    replies.draft_create = whole;
    replies.draft_images = { images: [{ content_id: "sig1@regards", mime: "image/png", data: LOGO }] };
    if (started) await newDraft("a1");
    const closeRef = await open();
    await waitFor(() => expect(document.querySelector("[contenteditable] img[data-cid]")).not.toBeNull());
    expect(calls("draft_attach_image")).toHaveLength(0);
    const html = await keptHtml(closeRef);
    if (html !== null) expect(times(html, "Sam Rivera")).toBe(1);
    expect(calls("draft_attach_image")).toHaveLength(0);
    expect(document.querySelectorAll("[contenteditable] img[data-cid]")).toHaveLength(1);
  });
});
