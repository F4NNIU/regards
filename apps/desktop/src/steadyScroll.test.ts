// What the reading pane measures to hold still (#363): which card the reader
// is at, and the room the last card needs to be read from the top.
import { describe, expect, it } from "vitest";
import { anchorAmong, roomBelow } from "./steadyScroll";

describe("the card the reader is at", () => {
  const cards = [
    { top: -300, bottom: -10 },
    { top: -10, bottom: 400 },
    { top: 410, bottom: 460 },
  ];

  it("is the first one still showing at the pane's top, with how far above it began", () => {
    expect(anchorAmong(0, cards)).toEqual({ index: 1, offset: -10 });
  });

  it("is the first one below, when the top falls between two", () => {
    expect(anchorAmong(405, cards)).toEqual({ index: 2, offset: 5 });
  });

  it("is none past the last card", () => {
    expect(anchorAmong(500, cards)).toBeNull();
  });
});

describe("the room under a conversation", () => {
  it("lets the last card's top reach the pane's top", () => {
    // A 600px pane; 150px from the last card's top to the end; 40px of padding.
    expect(roomBelow(600, 150, 40)).toBe(410);
  });

  it("is none when the last card is taller than the pane", () => {
    expect(roomBelow(600, 900, 40)).toBe(0);
  });
});
