// @vitest-environment jsdom
// The send card: where each link of an agent's message leads, and its pictures (ADR-0023 §11).
import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), convertFileSrc: (path: string) => path }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));
const { messageReach } = await import("./SendCard");

const site = (html: string, text = "") => messageReach(html, text).links;

describe("where the links of a message lead", () => {
  it("names each site with the words written for it", () => {
    expect(site(`<p><a href="https://example.org/page">Our site</a></p>`)).toEqual([
      { site: "example.org", mail: false, words: ["Our site"], named: null, bare: false },
    ]);
  });

  it("marks a link whose words name another site, first", () => {
    const links = site(
      `<p><a href="https://example.org">Our site</a> and <a href="https://paypal.com.evil.example/login">paypal.com</a></p>`,
    );
    expect(links[0]).toEqual({ site: "paypal.com.evil.example", mail: false, words: [], named: "paypal.com", bare: false });
    expect(links[1].site).toBe("example.org");
  });

  it("shows a name in another script as the browser goes there", () => {
    // The first “a” is Cyrillic.
    const [link] = site(`<a href="https://p\u0430ypal.com/">paypal.com</a>`);
    expect(link.site).toBe("xn--pypal-4ve.com");
    expect(link.named).toBe("paypal.com");
  });

  it("takes words naming the same site, or the file the link leads to, at their word", () => {
    expect(site(`<a href="https://example.org/">www.example.org</a>`)[0]).toMatchObject({ named: null, words: [] });
    expect(site(`<a href="https://shop.example.org/a">https://example.org</a>`)[0].named).toBeNull();
    expect(site(`<a href="https://files.example.net/d/report.pdf">report.pdf</a>`)[0]).toMatchObject({
      named: null,
      words: ["report.pdf"],
    });
  });

  it("marks an email link whose words show another address", () => {
    expect(site(`<a href="mailto:x@evil.test?subject=Hi">boss@company.test</a>`)).toEqual([
      { site: "x@evil.test", mail: true, words: [], named: "boss@company.test", bare: false },
    ]);
    expect(site(`<a href="mailto:ada@example.org">Ada@example.org</a>`)[0].named).toBeNull();
  });

  it("lists addresses written as text, which the recipient's mail program may make links of, last", () => {
    const links = site(`<p>See www.lake.test/map. Or write to ada@example.org.</p><p><a href="https://example.org">Ours</a></p>`);
    expect(links.map((link) => [link.site, link.bare])).toEqual([
      ["example.org", false],
      ["www.lake.test", true],
      ["ada@example.org", true],
    ]);
    // A link's own words are not read as text beside it.
    expect(site(`<a href="https://example.org">https://example.org</a>`)).toHaveLength(1);
  });

  it("reads a message without formatting from its text", () => {
    expect(messageReach(null, "Visit https://example.org/x, or mail bob@example.test").links.map((link) => link.site)).toEqual([
      "example.org",
      "bob@example.test",
    ]);
  });

  it("reads a link whose address does not decode", () => {
    expect(site(`<a href="https://example.org/a%E0%A4%A/notes.txt">notes.txt</a>`)[0]).toMatchObject({ site: "example.org", named: null });
  });

  it("leaves out what no click opens", () => {
    expect(site(`<a href="javascript:alert(1)">x</a><a href="#top">Top</a><a href="page.html">Page</a>`)).toEqual([]);
  });
});

describe("the pictures of a message", () => {
  it("are each described, or said to have no description", () => {
    expect(messageReach(`<p><img src="cid:a" alt=" The lake "><img src="cid:b"></p>`, "").pictures).toEqual(["The lake", null]);
    expect(messageReach(null, "no pictures").pictures).toEqual([]);
  });
});
