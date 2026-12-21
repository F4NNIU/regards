import { describe, expect, it } from "vitest";
import { type Signature, signatureForms, signatureIn, stepSignature } from "./signatures";

const signature = (id: number, body: string): Signature => ({ id, name: `S${id}`, body, updated_at: 0 });

describe("signatures", () => {
  it("recognises a draft's signature by its text, the longest first", () => {
    const short = signature(1, "Ada");
    const formal = signature(2, "Ada Lovelace\nEngines Ltd");
    const list = [short, formal, signature(3, "  ")];
    expect(signatureIn("Hello\n\nAda Lovelace\nEngines Ltd", list)).toBe(formal);
    expect(signatureIn("Hello\n\nAda", list)).toBe(short);
    expect(signatureIn("Hello", list)).toBeNull();
  });

  it("may be in the text formatted or as its text alone; a plain one only as its text", () => {
    const plain = signature(1, "Ada\nEngines Ltd");
    expect(signatureForms(plain)).toEqual(["<p>Ada<br>Engines Ltd</p>"]);
    const card = { ...plain, html: "<p><strong>Ada</strong><br>Engines Ltd</p>" };
    expect(signatureForms(card)).toEqual(["<p><strong>Ada</strong><br>Engines Ltd</p>", "<p>Ada<br>Engines Ltd</p>"]);
    expect(signatureForms(null)).toEqual([]);
    expect(signatureForms(signature(2, "  "))).toEqual([]);
  });

  it("steps to the previous or next signature, round and round", () => {
    const list = [signature(1, "Ada"), signature(2, "Ada Lovelace"), signature(3, "A.")];
    expect(stepSignature(list, 1, 1)?.id).toBe(2);
    expect(stepSignature(list, 3, 1)?.id).toBe(1);
    expect(stepSignature(list, 1, -1)?.id).toBe(3);
    // From none: the first going forward, the last going back.
    expect(stepSignature(list, null, 1)?.id).toBe(1);
    expect(stepSignature(list, null, -1)?.id).toBe(3);
    expect(stepSignature([], null, 1)).toBeNull();
  });
});
