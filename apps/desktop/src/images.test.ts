import { describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const { attachImage, attachPictures, coloursAsMarks, coloursAsStyles, stylesForEditor, stylesForMail, toEditorHtml, toStoredHtml } =
  await import("./images");

describe("images in the text", () => {
  it("are kept by Content-ID, without their bytes, and shown from them again", () => {
    const edited = `<p>Look <img src="data:image/png;base64,AAAA" alt="Lake" data-cid="lake@regards"> there</p>`;
    const stored = toStoredHtml(edited);
    expect(stored).toBe(`<p>Look <img src="cid:lake@regards" alt="Lake"> there</p>`);
    expect(toEditorHtml(stored, [{ content_id: "lake@regards", mime: "image/png", data: "AAAA" }])).toBe(
      `<p>Look <img src="data:image/png;base64,AAAA" alt="Lake" data-cid="lake@regards"> there</p>`,
    );
  });

  it("leave other images alone, for the daemon to drop", () => {
    const web = `<p><img src="https://tracker.example/p.gif"></p>`;
    expect(toStoredHtml(web)).toBe(web);
    expect(toEditorHtml(`<p><img src="cid:gone@regards" alt=""></p>`, [])).toBe(
      `<p><img src="" alt="" data-cid="gone@regards"></p>`,
    );
  });

  it("are sent to the daemon as base64", async () => {
    invoke.mockResolvedValueOnce({ content_id: "x@regards", draft: { id: 4 } });
    await attachImage(4, { name: "paste.png", mime: "image/png", data: "AAAA" });
    expect(invoke).toHaveBeenLastCalledWith("draft_attach_image", {
      draftId: 4,
      name: "paste.png",
      mime: "image/png",
      data: "AAAA",
    });
  });
});

describe("colours and picture sizes in the text", () => {
  it("are kept as styles and sizes, and marked again for the editor", () => {
    const edited =
      `<p><span data-colour="#c62828" data-highlight="#fff59d">urgent</span> ` +
      `<img src="data:image/png;base64,AAAA" alt="" data-cid="lake@regards" width="320.4" height="180"></p>`;
    const stored = toStoredHtml(edited);
    expect(stored).toBe(
      `<p><span style="color: #c62828; background-color: #fff59d">urgent</span> ` +
        `<img src="cid:lake@regards" alt="" width="320" height="180"></p>`,
    );
    expect(toEditorHtml(stored, [{ content_id: "lake@regards", mime: "image/png", data: "AAAA" }])).toBe(
      `<p><span data-colour="#c62828" data-highlight="#fff59d">urgent</span> ` +
        `<img src="data:image/png;base64,AAAA" alt="" data-cid="lake@regards" width="320" height="180"></p>`,
    );
  });

  it("keep a list item's paragraph tight in mail, and mark it tight again for the editor", () => {
    const edited = "<ul><li><p>one</p></li><li><p>two</p></li></ul>";
    const mail = stylesForMail(edited);
    expect(mail).toBe('<ul><li><p style="margin: 0">one</p></li><li><p style="margin: 0">two</p></li></ul>');
    expect(stylesForEditor(mail)).toBe(edited);
  });

  it("keep a list item's indent beside its zero margin, and take both back", () => {
    const edited = '<ul><li><p data-indent="2">one</p></li></ul>';
    const mail = stylesForMail(edited);
    expect(mail).toBe('<ul><li><p style="margin: 0; margin-left: 80px">one</p></li></ul>');
    expect(stylesForEditor(mail)).toBe(edited);
    // A margin mail did not give us stays, for the daemon to judge.
    expect(stylesForEditor('<ul><li><p style="margin: 0; margin-left: 9px">one</p></li></ul>')).toBe(
      '<ul><li><p style="margin-left: 9px">one</p></li></ul>',
    );
  });

  it("leave other spans and styles alone, for the daemon to judge", () => {
    expect(coloursAsStyles(`<span data-colour="red">x</span><span>y</span>`)).toBe(`<span data-colour="red">x</span><span>y</span>`);
    expect(coloursAsMarks(`<span style="font-size: 40px">x</span>`)).toBe(`<span style="font-size: 40px">x</span>`);
  });

  it("carry fonts, sizes, indents and tables to mail and back", () => {
    const edited =
      `<p data-indent="2"><span data-font="serif" data-size="large">calm</span></p>` +
      `<table style="min-width: 75px"><colgroup><col style="min-width: 25px"></colgroup><tbody><tr><th colspan="1" rowspan="1"><p>Day</p></th></tr></tbody></table>`;
    const mail = stylesForMail(edited);
    expect(mail).toBe(
      `<p style="margin-left: 80px"><span style="font-family: Georgia, 'Times New Roman', serif; font-size: 18px">calm</span></p>` +
        `<table border="1" cellpadding="6" cellspacing="0"><tbody><tr><th colspan="1" rowspan="1"><p style="margin: 0">Day</p></th></tr></tbody></table>`,
    );
    expect(stylesForEditor(mail)).toContain(`<p data-indent="2"><span data-font="serif" data-size="large">calm</span></p>`);
    // An indent or size the composer does not offer stays as it is, for the daemon to judge.
    expect(stylesForEditor(`<p style="margin-left: 9px">x</p>`)).toBe(`<p style="margin-left: 9px">x</p>`);
  });
});

describe("a signature's pictures", () => {
  it("become the draft's own images, attached once each", async () => {
    invoke.mockReset();
    invoke.mockResolvedValueOnce({ content_id: "s1@regards", draft: { id: 4 } });
    const signature = `<p>Ada</p><p><img src="data:image/png;base64,AAAA" alt="Logo" width="120"><img src="data:image/png;base64,BB" alt="" data-cid="kept@regards"></p>`;
    expect(await attachPictures(4, signature)).toBe(
      `<p>Ada</p><p><img src="data:image/png;base64,AAAA" alt="Logo" data-cid="s1@regards" width="120"><img src="data:image/png;base64,BB" alt="" data-cid="kept@regards"></p>`,
    );
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenLastCalledWith("draft_attach_image", { draftId: 4, name: "signature-1.png", mime: "image/png", data: "AAAA" });
  });

  it("keep their layout into the message that goes out: a round photo stays round", async () => {
    invoke.mockReset();
    invoke.mockResolvedValueOnce({ content_id: "s1@regards", draft: { id: 4 } });
    const kept = '<p><img src="data:image/png;base64,AAAA" alt="" width="64" height="64" style="border-radius: 50%; display: block"></p>';
    const inMessage = await attachPictures(4, stylesForEditor(kept));
    expect(inMessage).toContain('data-cid="s1@regards" width="64" height="64" data-radius="50%" data-block="block">');
    expect(toStoredHtml(inMessage)).toBe(
      '<p><img src="cid:s1@regards" alt="" width="64" height="64" style="border-radius: 50%; display: block"></p>',
    );
  });
});
