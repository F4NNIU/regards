import type { KeyboardEvent as ReactKeyboardEvent } from "react";

/**
 * A key that belongs to an input method still composing text (Chinese,
 * Japanese, Korean…): Enter commits what was typed, the arrows choose among
 * candidates, Escape cancels. Ours to leave alone, or Enter would run the
 * highlighted command, pick a suggestion or send, and Escape close a window.
 *
 * WebKit (macOS) ends the composition before the committing Enter's keydown,
 * so `isComposing` is false then; its key code, 229, still tells.
 */
export function composing(event: KeyboardEvent | ReactKeyboardEvent): boolean {
  const native = "nativeEvent" in event ? event.nativeEvent : event;
  return native.isComposing || native.keyCode === 229;
}
