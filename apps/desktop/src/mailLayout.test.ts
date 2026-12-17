import { describe, expect, it } from "vitest";
import { stylesForEditor, stylesForMail } from "./images";
import { cellParagraphsAsMail, layoutAsMarks, layoutAsStyles } from "./mailLayout";

/** A signature as the daemon keeps it: a round photo beside the text, a green line between. */
const SIGNATURE =
  '<table border="0" cellpadding="0" cellspacing="0" style="width: 480px; border-collapse: collapse"><tbody><tr>' +
  '<td style="width: 96px; vertical-align: top; padding: 0 16px 0 0; border-right: 2px solid #1d7a61">' +
  '<p><img src="data:image/png;base64,AAAA" alt="" width="80" height="80" style="border-radius: 50%; display: block"></p></td>' +
  '<td style="vertical-align: middle; padding-left: 16px; background-color: #f6f8f7">' +
  '<p><span style="font-size: 16px; letter-spacing: 0.5px; text-transform: uppercase">Sam Rivera</span></p>' +
  '<p><a href="https://lumen.example" style="color: #1d7a61; text-decoration: none">lumen.example</a></p>' +
  "</td></tr></tbody></table>";

describe("a laid-out signature", () => {
  it("is marked for the editor, without inline styles", () => {
    const marked = stylesForEditor(SIGNATURE);
    expect(marked).not.toContain("style=");
    expect(marked).toContain('<table data-layout="1" data-width="480px">');
    expect(marked).toContain(
      '<td data-width="96px" data-valign="top" data-padding="0 16px 0 0" data-line-right="2px solid #1d7a61">',
    );
    expect(marked).toContain('<td data-valign="middle" data-padding="0 0 0 16px" data-background="#f6f8f7">');
    expect(marked).toContain('width="80" height="80" data-radius="50%" data-block="block">');
    expect(marked).toContain('<span data-size="16px" data-spacing="0.5px" data-caps="uppercase">Sam Rivera</span>');
    expect(marked).toContain('<a href="https://lumen.example" data-colour="#1d7a61" data-plain="none">');
  });

  it("goes out as it was written: no lines, its cells' paragraphs tight", () => {
    const mail = stylesForMail(stylesForEditor(SIGNATURE));
    expect(mail).toContain('<table border="0" cellpadding="0" cellspacing="0" style="border-collapse: collapse; width: 480px">');
    expect(mail).toContain(
      '<td style="width: 96px; vertical-align: top; padding: 0 16px 0 0; border-right: 2px solid #1d7a61"><p style="margin: 0">',
    );
    expect(mail).toContain('<td style="vertical-align: middle; padding: 0 0 0 16px; background-color: #f6f8f7"><p style="margin: 0">');
    expect(mail).toContain('style="border-radius: 50%; display: block"');
    expect(mail).toContain('<span style="font-size: 16px; letter-spacing: 0.5px; text-transform: uppercase">Sam Rivera</span>');
    expect(mail).toContain('<a href="https://lumen.example" style="color: #1d7a61; text-decoration: none">');
    expect(mail).not.toContain("data-");
  });

  it("leaves a table made in the composer with its lines", () => {
    const made = '<table style="min-width: 50px"><colgroup><col></colgroup><tbody><tr><td colspan="1" rowspan="1"><p>Mon</p></td></tr></tbody></table>';
    expect(stylesForMail(made)).toBe(
      '<table border="1" cellpadding="6" cellspacing="0"><tbody><tr><td colspan="1" rowspan="1"><p style="margin: 0">Mon</p></td></tr></tbody></table>',
    );
    // Kept with its lines, it is not laid out when opened again.
    expect(layoutAsMarks('<table border="1" cellpadding="6" cellspacing="0">')).toBe('<table border="1" cellpadding="6" cellspacing="0">');
  });

  it("keeps what mail did not give us as a style, for the daemon to judge", () => {
    expect(layoutAsMarks('<td style="width: 5000px; position: fixed">')).toBe('<td style="width: 5000px; position: fixed">');
    expect(layoutAsMarks('<td style="vertical-align: top; float: left">')).toBe('<td style="float: left" data-valign="top">');
    expect(layoutAsMarks('<img src="x" style="border-radius: 2000px">')).toBe('<img src="x" style="border-radius: 2000px">');
    // A mark the editor holds with a value mail would not take is left out.
    expect(layoutAsStyles('<td data-width="5000px" data-valign="top">')).toBe('<td style="vertical-align: top">');
    expect(layoutAsStyles('<a href="x" data-colour="red">')).toBe('<a href="x">');
  });

  it("adds the zero margin to every paragraph in a cell, once, beside any other style", () => {
    expect(cellParagraphsAsMail("<p>out</p><table><tr><td><p>a</p><p>b</p></td></tr></table><p>after</p>")).toBe(
      '<p>out</p><table><tr><td><p style="margin: 0">a</p><p style="margin: 0">b</p></td></tr></table><p>after</p>',
    );
    expect(cellParagraphsAsMail('<td><p style="margin-left: 40px">x</p></td>')).toBe(
      '<td><p style="margin: 0; margin-left: 40px">x</p></td>',
    );
    expect(cellParagraphsAsMail('<td><p style="margin: 0">x</p></td>')).toBe('<td><p style="margin: 0">x</p></td>');
  });
});
