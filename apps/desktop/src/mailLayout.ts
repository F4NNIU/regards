/**
 * Layouts in written HTML (a signature with its logo beside the text, a
 * line between): table and cell widths, alignment, padding, lines along a
 * cell's side, backgrounds, rounded pictures, link colours. Mail carries
 * them as styles, which the daemon checks (`sanitize_outgoing`); the app's
 * CSP allows no inline styles, so the editor marks them with `data-`
 * attributes, shown by rules made for the values in use (`showLayout`).
 */

/** What each mark may hold, as the daemon keeps it. */
const HEX = /^#[0-9a-f]{6}$/;
const PIXELS = (most: number) => (value: string) => {
  if (value === "0") return true;
  const found = /^(\d{1,4})px$/.exec(value);
  return found !== null && Number(found[1]) <= most;
};
const WIDTH = (value: string) => {
  const percent = /^(\d{1,3})%$/.exec(value);
  if (percent) return Number(percent[1]) >= 1 && Number(percent[1]) <= 100;
  return value !== "0" && PIXELS(1200)(value);
};
const PADDING = (value: string) => {
  const sides = value.split(" ");
  return sides.length === 4 && sides.every(PIXELS(48));
};
const LINE = (value: string) => {
  const [thickness, kind, colour, ...rest] = value.split(" ");
  return rest.length === 0 && kind === "solid" && thickness !== "0" && PIXELS(6)(thickness ?? "") && HEX.test(colour ?? "");
};
const RADIUS = (value: string) => value === "50%" || PIXELS(999)(value);
const TEXT_SIZE = (value: string) => {
  const found = /^(\d{2})px$/.exec(value);
  return found !== null && Number(found[1]) >= 10 && Number(found[1]) <= 32;
};
const SPACING = (value: string) => /^(?:[0-3](?:\.5)?|4)px$/.test(value) && value !== "0px";
const ONE_OF = (...values: string[]) => (value: string) => values.includes(value);

const SIDES = ["top", "right", "bottom", "left"] as const;

/** A mark, the style it stands for, and the values it may hold. */
interface Mark {
  attribute: string;
  property: string;
  valid: (value: string) => boolean;
}

const CELL: Mark[] = [
  { attribute: "data-width", property: "width", valid: WIDTH },
  { attribute: "data-valign", property: "vertical-align", valid: ONE_OF("top", "middle", "bottom") },
  { attribute: "data-align", property: "text-align", valid: ONE_OF("left", "center", "right") },
  { attribute: "data-padding", property: "padding", valid: PADDING },
  ...SIDES.map((side) => ({ attribute: `data-line-${side}`, property: `border-${side}`, valid: LINE })),
  { attribute: "data-background", property: "background-color", valid: (value: string) => HEX.test(value) },
];
const PICTURE: Mark[] = [
  { attribute: "data-radius", property: "border-radius", valid: RADIUS },
  { attribute: "data-block", property: "display", valid: ONE_OF("block") },
  { attribute: "data-valign", property: "vertical-align", valid: ONE_OF("top", "middle", "bottom") },
];
const LINK: Mark[] = [
  { attribute: "data-colour", property: "color", valid: (value: string) => HEX.test(value) },
  { attribute: "data-plain", property: "text-decoration", valid: ONE_OF("none") },
];

/** Marks on text (`<span>`) besides the composer's colour, font and size. */
export const TEXT_MARKS: Mark[] = [
  { attribute: "data-spacing", property: "letter-spacing", valid: SPACING },
  { attribute: "data-caps", property: "text-transform", valid: ONE_OF("uppercase") },
];

/** A text size the composer does not offer, in pixels: `14px`. */
export const otherTextSize = (value: string | undefined) => (value !== undefined && TEXT_SIZE(value) ? value : undefined);

const TAG = (name: string) => new RegExp(`<${name}\\b[^>]*>`, "g");
const attribute = (tag: string, name: string) => new RegExp(`(?:\\s)${name}="([^"]*)"`).exec(tag)?.[1];
const without = (tag: string, name: string) => tag.replace(new RegExp(`\\s${name}="[^"]*"`), "");

/** An inline style's declarations, each value trimmed, names in lower case. */
function declarations(style: string): Map<string, string> {
  const found = new Map<string, string>();
  for (const declaration of style.split(";")) {
    const at = declaration.indexOf(":");
    if (at < 0) continue;
    found.set(declaration.slice(0, at).trim().toLowerCase(), declaration.slice(at + 1).trim().replace(/\s+/g, " "));
  }
  return found;
}

/** `16px` from `16px`, and `0` from `0px` or `0`. */
const pixels = (value: string) => (/^0(?:px)?$/i.test(value) ? "0" : value.toLowerCase());

/** A cell's padding as four sides, from `padding` and `padding-…`. */
function padding(styles: Map<string, string>): string | undefined {
  const given = styles.get("padding")?.split(" ").map(pixels);
  let sides: string[] | undefined;
  if (given && given.length >= 1 && given.length <= 4) {
    const [top, right = top, bottom = top, left = right] = given;
    sides = [top, right, bottom, left];
  }
  SIDES.forEach((side, at) => {
    const one = styles.get(`padding-${side}`);
    if (one === undefined) return;
    sides ??= ["0", "0", "0", "0"];
    sides[at] = pixels(one);
  });
  const value = sides?.join(" ");
  return value !== undefined && PADDING(value) ? value : undefined;
}

/** The marks for a tag's style; what is left of the style stays, for the daemon to judge. */
function marked(tag: string, marks: Mark[], read: (styles: Map<string, string>) => [string, string][]): string {
  const style = attribute(tag, "style");
  if (style === undefined) return tag;
  const styles = declarations(style);
  const found = read(styles).filter(([name, value]) => marks.some((mark) => mark.attribute === name && mark.valid(value)));
  if (found.length === 0) return tag;
  const used = new Set(found.map(([name]) => marks.find((mark) => mark.attribute === name)?.property));
  const rest = [...styles].filter(([name]) => !used.has(name) && !(name.startsWith("padding") && used.has("padding")));
  let out = without(tag, "style");
  if (rest.length > 0) out = out.replace(/>$/, ` style="${rest.map(([name, value]) => `${name}: ${value}`).join("; ")}">`);
  return out.replace(/>$/, `${found.map(([name, value]) => ` ${name}="${value}"`).join("")}>`);
}

const lower = (value: string | undefined) => value?.toLowerCase();

/** Mail's layout styles as the editor marks them. */
export function layoutAsMarks(html: string): string {
  return html
    .replace(TAG("table"), (tag) => {
      // Without lines (none said, or none wanted): laid out, as a signature is.
      const border = attribute(tag, "border");
      if (border !== undefined && border !== "0") return tag;
      const width = declarations(attribute(tag, "style") ?? "").get("width");
      const kept = without(without(without(without(tag, "style"), "border"), "cellpadding"), "cellspacing");
      return kept.replace(/>$/, ` data-layout="1"${width && WIDTH(width) ? ` data-width="${width}"` : ""}>`);
    })
    .replace(/<t[dh]\b[^>]*>/g, (tag) =>
      marked(tag, CELL, (styles) => {
        const found: [string, string][] = [];
        const width = styles.get("width");
        if (width) found.push(["data-width", width.toLowerCase()]);
        const valign = lower(styles.get("vertical-align"));
        if (valign) found.push(["data-valign", valign]);
        const align = lower(styles.get("text-align"));
        if (align) found.push(["data-align", align]);
        const pad = padding(styles);
        if (pad) found.push(["data-padding", pad]);
        for (const side of SIDES) {
          const line = styles.get(`border-${side}`);
          if (line) found.push([`data-line-${side}`, line.replace(/#[0-9a-f]{6}/i, (hex) => hex.toLowerCase())]);
        }
        const background = lower(styles.get("background-color"));
        if (background) found.push(["data-background", background]);
        return found;
      }),
    )
    .replace(TAG("img"), (tag) =>
      marked(tag, PICTURE, (styles) => {
        const found: [string, string][] = [];
        const radius = lower(styles.get("border-radius"));
        if (radius) found.push(["data-radius", pixels(radius)]);
        if (lower(styles.get("display")) === "block") found.push(["data-block", "block"]);
        const valign = lower(styles.get("vertical-align"));
        if (valign) found.push(["data-valign", valign]);
        return found;
      }),
    )
    .replace(TAG("a"), (tag) =>
      marked(tag, LINK, (styles) => {
        const found: [string, string][] = [];
        const colour = lower(styles.get("color"));
        if (colour) found.push(["data-colour", colour]);
        if (lower(styles.get("text-decoration")) === "none") found.push(["data-plain", "none"]);
        return found;
      }),
    );
}

/** The editor's layout marks as the styles mail carries. */
export function layoutAsStyles(html: string): string {
  const styled = (tag: string, marks: Mark[]) => {
    let out = tag;
    const styles: string[] = [];
    for (const mark of marks) {
      const value = attribute(out, mark.attribute);
      if (value === undefined) continue;
      out = without(out, mark.attribute);
      if (mark.valid(value)) styles.push(`${mark.property}: ${value}`);
    }
    return styles.length > 0 ? out.replace(/>$/, ` style="${styles.join("; ")}">`) : out;
  };
  return html
    .replace(/<t[dh]\b[^>]*>/g, (tag) => styled(tag, CELL))
    .replace(TAG("img"), (tag) => styled(tag, PICTURE))
    .replace(TAG("a"), (tag) => styled(tag, LINK));
}

/** A laid-out table as mail draws it: no lines, no room but its cells' own. */
export function layoutTableForMail(tag: string): string | undefined {
  if (attribute(tag, "data-layout") === undefined) return undefined;
  const width = attribute(tag, "data-width");
  const style = ["border-collapse: collapse", ...(width && WIDTH(width) ? [`width: ${width}`] : [])].join("; ");
  return `<table border="0" cellpadding="0" cellspacing="0" style="${style}">`;
}

/**
 * Mail clients give a cell's paragraphs their own margins; the composer's
 * `.compose-body td p` rule does not travel with the mail, so the HTML
 * carries the same zero margin.
 */
export function cellParagraphsAsMail(html: string): string {
  // How many cells the text is in at that point (tables can be nested).
  let depth = 0;
  return html.replace(/<(\/?)(td|th|p)\b([^>]*)>/g, (tag, closing: string, name: string, rest: string) => {
    if (name !== "p") {
      depth = Math.max(0, depth + (closing ? -1 : 1));
      return tag;
    }
    if (closing || depth === 0) return tag;
    const style = attribute(` ${rest}`, "style");
    if (style !== undefined && /(?:^|;)\s*margin\s*:\s*0\b/.test(style)) return tag;
    const kept = without(` ${rest}`, "style").trim();
    const styles = ["margin: 0", ...(style ? [style] : [])].join("; ");
    return `<p${kept ? ` ${kept}` : ""} style="${styles}">`;
  });
}

// Showing the marks: a rule for each value in use, in a style sheet of the
// page's own (the CSP lets script add rules, not inline styles).

/** Marks whose values the rules are made for, by the elements they mark. */
const SHOWN: { selector: string; marks: Mark[] }[] = [
  { selector: "td, th", marks: CELL },
  { selector: "table", marks: [{ attribute: "data-width", property: "width", valid: WIDTH }] },
  { selector: "img", marks: PICTURE },
  { selector: "a", marks: LINK },
  {
    selector: "span",
    marks: [
      { attribute: "data-colour", property: "color", valid: (value: string) => HEX.test(value) },
      { attribute: "data-highlight", property: "background", valid: (value: string) => HEX.test(value) },
      { attribute: "data-size", property: "font-size", valid: TEXT_SIZE },
      ...TEXT_MARKS,
    ],
  },
];

let sheet: CSSStyleSheet | null | undefined;
const made = new Set<string>();

/** A style sheet rules can be added to: the page's own, made once. */
function rules(): CSSStyleSheet | null {
  if (sheet !== undefined) return sheet;
  sheet = null;
  try {
    const own = new CSSStyleSheet();
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, own];
    sheet = own;
  } catch {
    // Without constructed style sheets, one of the app's own.
    for (const found of Array.from(document.styleSheets)) {
      try {
        void found.cssRules;
        sheet = found;
        break;
      } catch {
        // Another origin's: not readable, nor writable.
      }
    }
  }
  return sheet;
}

/** Show the layout marks under `root` (an editor's text) as they will look in mail. */
export function showLayout(root: Element) {
  const target = rules();
  if (!target) return;
  for (const { selector, marks } of SHOWN) {
    for (const mark of marks) {
      for (const element of Array.from(root.querySelectorAll(`[${mark.attribute}]`))) {
        if (!element.matches(selector)) continue;
        const value = element.getAttribute(mark.attribute) ?? "";
        const key = `${selector}|${mark.attribute}|${value}`;
        if (made.has(key) || !mark.valid(value)) continue;
        made.add(key);
        const scoped = selector
          .split(",")
          // The class twice: above the laid-out table's own resets (styles.css).
          .map((one) => `.compose-body.compose-body ${one.trim()}[${mark.attribute}="${value}"]`)
          .join(", ");
        try {
          target.insertRule(`${scoped} { ${mark.property}: ${value}; }`, target.cssRules.length);
        } catch {
          // A value the browser does not take: shown without it.
        }
      }
    }
  }
}
