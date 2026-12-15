// @vitest-environment jsdom
// The script a message's page runs (src-tauri/src/mail_frame.rs, RELAY): its
// links show their real address, for "Copy link" and dragging (#343); our
// `/open` link, with its token, stands in only for a click, and the token
// never leaves the page.
import { afterEach, describe, expect, it } from "vitest";
import source from "../src-tauri/src/mail_frame.rs?raw";

const start = source.indexOf('const RELAY: &str = "') + 'const RELAY: &str = "'.length;
const relay = source.slice(start, source.indexOf('";', start)).replace(/\\\r?\n\s*/g, "");

const real = "https://example.test/a?b=1&c=d e";

/** What each case added to the window, taken away after it. */
const added: [string, EventListener, AddEventListenerOptions | boolean | undefined][] = [];
const listen = (type: string, listener: EventListener, options?: AddEventListenerOptions | boolean) => {
  window.addEventListener(type, listener, options);
  added.push([type, listener, options]);
};

/** The message's page served from `origin`, its script run. */
function page(origin: string) {
  const opener = `${origin}/open?t=secret&url=${encodeURIComponent(real)}`;
  document.body.innerHTML = `
    <a id="web" href="${opener}">site <b id="inner">bold</b></a>
    <a id="mail" href="mailto:ada@example.test">mail</a>
    <a id="foreign" href="https://evil.test/open?t=x&amp;url=${encodeURIComponent("https://other.test/")}">foreign</a>`;
  const { protocol, host } = new URL(origin);
  new Function("location", "addEventListener", relay)({ protocol, host }, listen);
  const sent: unknown[] = [];
  listen("message", (event) => sent.push((event as MessageEvent).data));
  const element = (id: string) => document.getElementById(id) as HTMLElement;
  return { opener, sent, element };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 10));

afterEach(() => {
  for (const [type, listener, options] of added.splice(0)) {
    window.removeEventListener(type, listener, options);
  }
  document.body.innerHTML = "";
});

describe.each([
  ["Windows", "http://regards-mail.localhost"],
  ["macOS and Linux", "regards-mail://localhost"],
])("a message's links (%s)", (_, origin) => {
  it("show their real address, and nothing else is touched", () => {
    const { element } = page(origin);
    expect(element("web").getAttribute("href")).toBe(real);
    expect(document.body.innerHTML).not.toContain("secret");
    expect(element("mail").getAttribute("href")).toBe("mailto:ada@example.test");
    expect(element("foreign").getAttribute("href")).toMatch(/^https:\/\/evil\.test\/open/);
  });

  it("open through ours on a click, then show the real address again", async () => {
    const { opener, element } = page(origin);
    const opened: (string | null)[] = [];
    // Listeners on the way up run before the link's own action, which jsdom can't do.
    const look = (event: Event) => {
      opened.push(element("web").getAttribute("href"));
      event.preventDefault();
    };
    document.addEventListener("click", look);
    element("inner").click();
    element("inner").click();
    document.removeEventListener("click", look);
    expect(opened).toEqual([opener, opener]);
    await settle();
    expect(element("web").getAttribute("href")).toBe(real);
  });

  it("tell the reading pane where they go, never the token", async () => {
    const { sent, element } = page(origin);
    for (const id of ["inner", "mail", "foreign"]) {
      element(id).dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    }
    await settle();
    const links = sent.flatMap((data) =>
      data && typeof data === "object" && "regardsMailLink" in data ? [data.regardsMailLink] : [],
    );
    expect(links).toEqual([real, "mailto:ada@example.test", null]);
    expect(JSON.stringify(sent)).not.toContain("secret");
  });
});
