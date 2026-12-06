import { describe, expect, it } from "vitest";
import { plainBlocks } from "./paste";

/** A paragraph of one line of text, or of none. */
const paragraph = (...lines: string[]) =>
  lines.length === 0
    ? { type: "paragraph" }
    : {
        type: "paragraph",
        content: lines.flatMap((line, index) => [
          ...(index > 0 ? [{ type: "hardBreak" }] : []),
          ...(line === "" ? [] : [{ type: "text", text: line }]),
        ]),
      };

describe("a text pasted as plain text", () => {
  it("is one paragraph when it is one line", () => {
    expect(plainBlocks("A line")).toEqual([paragraph("A line")]);
  });

  it("breaks the line at a newline, keeping one paragraph", () => {
    expect(plainBlocks("One\nTwo")).toEqual([paragraph("One", "Two")]);
    expect(plainBlocks("One\r\nTwo")).toEqual([paragraph("One", "Two")]);
    expect(plainBlocks("One\rTwo")).toEqual([paragraph("One", "Two")]);
  });

  it("starts a new paragraph at a blank line", () => {
    expect(plainBlocks("One\n\nTwo")).toEqual([paragraph("One"), paragraph("Two")]);
  });

  it("adds nothing for the blank lines after it", () => {
    expect(plainBlocks("One\n\n\n")).toEqual([paragraph("One")]);
    expect(plainBlocks("One\n\n\n\nTwo\n")).toEqual([paragraph("One"), paragraph("Two")]);
  });

  it("keeps one blank paragraph when it starts with blank lines", () => {
    expect(plainBlocks("\n\nOne")).toEqual([paragraph(), paragraph("One")]);
  });

  it("is nothing at all when the clipboard holds no text, or only spaces", () => {
    expect(plainBlocks("")).toEqual([]);
    expect(plainBlocks("\n\n \n")).toEqual([]);
  });

  it("carries no markup: what it came with is just characters", () => {
    expect(plainBlocks("<b>bold</b> & more")).toEqual([paragraph("<b>bold</b> & more")]);
  });
});
