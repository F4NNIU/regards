import { describe, expect, it } from "vitest";
import { zoomStep } from "./prefs";
import { COMMANDS, characterKey, composing, compositionEnd, keyName, menuKey, placeName, refusedKey } from "./shortcuts";

describe("single-key shortcuts", () => {
  it("are one character, shifted or not", () => {
    for (const name of ["e", "#", "?", "/", "Shift+R", "Shift+A"]) expect(characterKey(name)).toBe(true);
  });

  it("leave out named keys and Ctrl/Cmd combinations", () => {
    for (const name of ["Escape", "ArrowDown", "Delete", "Enter", "Mod+k", "Mod+,", "Mod+Shift+T", "Shift+Delete"]) {
      expect(characterKey(name)).toBe(false);
    }
  });
});

describe("digit keys by their place", () => {
  const press = (code: string, mods: Partial<Record<"shiftKey" | "ctrlKey" | "altKey" | "metaKey", boolean>> = {}) =>
    ({ code, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, ...mods }) as KeyboardEvent;

  it("name Shift and a digit the same on every layout", () => {
    expect(placeName(press("Digit1", { shiftKey: true }))).toBe("Shift+1");
    expect(characterKey("Shift+1")).toBe(true);
  });

  it("name Ctrl+Alt and a digit, which is AltGr on Windows", () => {
    expect(placeName(press("Digit3", { ctrlKey: true, altKey: true }))).toBe("Mod+Alt+3");
  });

  it("name Ctrl and a digit, with Shift or not, and the backslash key", () => {
    expect(placeName(press("Digit1", { ctrlKey: true }))).toBe("Mod+1");
    expect(placeName(press("Digit1", { shiftKey: true, ctrlKey: true }))).toBe("Mod+Shift+1");
    expect(placeName(press("Backslash", { shiftKey: true, ctrlKey: true }))).toBe("Mod+Shift+\\");
  });

  it("leave other keys to their typed name", () => {
    expect(placeName(press("Digit1"))).toBe(null);
    expect(placeName(press("KeyA", { shiftKey: true }))).toBe(null);
    expect(placeName(press("Digit1", { altKey: true }))).toBe(null);
  });
});

describe("keys of an input method", () => {
  const press = (isComposing: boolean, keyCode: number) => ({ isComposing, keyCode }) as KeyboardEvent;

  it("are a composition's keydowns, by isComposing or the older 229", () => {
    expect(composing(press(true, 229))).toBe(true);
    expect(composing(press(true, 13))).toBe(true);
    expect(composing(press(false, 229))).toBe(true);
    expect(composing(press(false, 13))).toBe(false);
  });

  it("on WebKit, also the keydown that commits the composition, until the timeout clears it", async () => {
    compositionEnd();
    expect(composing(press(false, 13))).toBe(true);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(composing(press(false, 13))).toBe(false);
  });
});

describe("the plain paste's key", () => {
  it("is Ctrl/Command, Shift and V", () => {
    // Named as the app names the platform's key (shortcuts.ts): ⌘ on a Mac.
    const mac = /Mac|iPhone|iPad/.test(navigator.platform);
    const event = { key: "V", shiftKey: true, metaKey: mac, ctrlKey: !mac, getModifierState: () => false };
    expect(keyName(event as unknown as KeyboardEvent)).toBe("Mod+Shift+V");
  });

  it("is the composer's, and cannot be taken from the text's own keys", () => {
    expect(COMMANDS.find((command) => command.id === "pasteText")?.keys).toEqual({
      standard: ["Mod+Shift+V"],
      classic: ["Mod+Shift+V"],
    });
    expect(refusedKey("pasteText", ["Mod+Shift+V"])).toBe(null);
  });
});

describe("a key for a system menu", () => {
  it("names Ctrl/Command and the key as the menu does", () => {
    expect(menuKey("Mod+Shift+V")).toBe("CmdOrCtrl+Shift+V");
    expect(menuKey("Mod+v")).toBe("CmdOrCtrl+V");
    expect(menuKey("Mod+Alt+7")).toBe("CmdOrCtrl+Alt+7");
    expect(menuKey("Mod+Shift+ArrowUp")).toBe("CmdOrCtrl+Shift+Up");
    expect(menuKey("Mod+Shift+ ")).toBe("CmdOrCtrl+Shift+Space");
  });

  it("is none where a menu cannot take the key", () => {
    // A bare key there would take that key away from the text.
    expect(menuKey("v")).toBe(null);
    expect(menuKey(undefined)).toBe(null);
    // A symbol only the page reads, and modifiers a menu does not know.
    expect(menuKey("Mod+Shift+\\")).toBe(null);
    expect(menuKey("Mod+Shift+?")).toBe(null);
    expect(menuKey("Mod+Hyper+V")).toBe(null);
  });
});

describe("zoom steps", () => {
  it("go up and down the offered steps, and stop at the ends", () => {
    expect(zoomStep(1, 1)).toBe(1.1);
    expect(zoomStep(1.5, 1)).toBe(1.75);
    expect(zoomStep(2, 1)).toBe(2);
    expect(zoomStep(1, -1)).toBe(0.9);
    expect(zoomStep(0.9, -1)).toBe(0.9);
  });

  it("from a zoom between steps, go to the nearest step in that direction", () => {
    expect(zoomStep(1.3, 1)).toBe(1.5);
    expect(zoomStep(1.3, -1)).toBe(1.25);
  });
});
