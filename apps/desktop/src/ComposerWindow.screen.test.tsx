// @vitest-environment jsdom
// The composer in a window of its own: keeping a message as a template says what came of it.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Written } from "./templates";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
// The composer itself has its own tests; here, only what it asks the window for.
type Asked = { pickTemplate: (anchor: { x: number; y: number }, written: Written) => Promise<unknown>; pickSendTime: () => Promise<number | null> };
let asked: Asked;
vi.mock("./Composer", () => ({
  Composer: (props: Asked) => {
    asked = props;
    return null;
  },
}));
const { ComposerWindow } = await import("./ComposerWindow");

Element.prototype.scrollIntoView ??= () => {};

const written = { subject: "Invoice", html: "<p>Hello</p>", to: [], cc: [], bcc: [], draftId: 7 } as unknown as Written;
let save: () => Promise<unknown>;

beforeEach(() => {
  invoke.mockImplementation((command: string) => {
    if (command === "template_list") return Promise.resolve({ templates: [] });
    if (command === "template_save") return save();
    return Promise.resolve(null);
  });
});
afterEach(cleanup);

const keep = async () => {
  render(<ComposerWindow draftId={7} />);
  await act(async () => void asked.pickTemplate({ x: 0, y: 0 }, written));
  await act(async () => fireEvent.click(screen.getByText("Save this message as a template")));
};

describe("a message kept as a template from its own window", () => {
  it("says it was kept", async () => {
    save = () => Promise.resolve({ id: 1, name: "Invoice" });
    await keep();
    expect(screen.getByRole("status").textContent).toContain("Saved as the template “Invoice”");
  });

  it("says why it was not", async () => {
    save = () => Promise.reject("the disk is full");
    await keep();
    expect(screen.getByRole("alert").textContent).toContain("the disk is full");
  });

  it("does not offer to edit templates, which only the main window can", async () => {
    render(<ComposerWindow draftId={7} />);
    await act(async () => void asked.pickTemplate({ x: 0, y: 0 }, written));
    expect(screen.queryByText("Write a template…")).toBeNull();
  });
});

describe("a time asked for", () => {
  it("is the one picked, or none when the page is dismissed", async () => {
    render(<ComposerWindow draftId={7} />);
    let answer: Promise<number | null> = Promise.resolve(null);
    await act(async () => void (answer = asked.pickSendTime()));
    await act(async () => fireEvent.click(screen.getAllByRole("option")[0]!));
    expect(await answer).toBeGreaterThan(Date.now());

    await act(async () => void (answer = asked.pickSendTime()));
    await act(async () => fireEvent.keyDown(screen.getByRole("combobox"), { key: "Escape" }));
    expect(await answer).toBeNull();
  });
});
