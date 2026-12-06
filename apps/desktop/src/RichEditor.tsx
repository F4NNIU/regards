import { type Editor, Extension } from "@tiptap/core";
import { listen } from "@tauri-apps/api/event";
import { Icon } from "./icons";
import Image from "@tiptap/extension-image";
import { Table, TableCell, TableHeader, TableRow } from "@tiptap/extension-table";
import { TextStyle } from "@tiptap/extension-text-style";
import { EditorContent, useEditor, useEditorState } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { IMAGE_TYPES } from "./images";
import { showEditorMenu } from "./editorMenu";
import { pasteFromClipboard } from "./paste";
import { commandOf, composing, compositionEnd } from "./shortcuts";
// ProseMirror's base styles as files: the app's CSP allows no injected <style>.
import "prosemirror-view/style/prosemirror.css";
import "prosemirror-gapcursor/style/gapcursor.css";
import { t } from "./i18n";
import { Select } from "./SettingsControls";

/** An image in the text, shown from its bytes, marked with its Content-ID (images.ts). */
const InlineImage = Image.extend({
  addAttributes() {
    return {
      ...this.parent?.(),
      cid: {
        default: null,
        parseHTML: (element) => element.getAttribute("data-cid"),
        renderHTML: (attributes) => (attributes.cid ? { "data-cid": attributes.cid } : {}),
      },
    };
  },
}).configure({
  inline: true,
  allowBase64: true,
  // Made smaller or larger from a corner, keeping its proportions.
  resize: {
    enabled: true,
    directions: ["top-left", "top-right", "bottom-left", "bottom-right"],
    minWidth: 32,
    minHeight: 32,
    alwaysPreserveAspectRatio: true,
  },
});

/**
 * Colour, highlight, font and size on a span of text. The app's CSP allows
 * no inline styles, so the editor marks them with `data-colour`,
 * `data-highlight`, `data-font` and `data-size` (shown by styles.css, for
 * those offered below); the HTML kept and sent has them as styles
 * (`toStoredHtml`).
 */
const Colours = TextStyle.extend({
  addAttributes() {
    const kept = (name: string) => ({
      default: null,
      parseHTML: (element: HTMLElement) => element.getAttribute(`data-${name}`),
      renderHTML: (attributes: Record<string, unknown>) =>
        attributes[name] ? { [`data-${name}`]: attributes[name] as string } : {},
    });
    return { ...this.parent?.(), colour: kept("colour"), highlight: kept("highlight"), font: kept("font"), size: kept("size") };
  },
});

declare module "@tiptap/core" {
  interface Commands<ReturnType> {
    indent: {
      /** One step further in (a list item: one level down). */
      indent: () => ReturnType;
      /** One step back out. */
      outdent: () => ReturnType;
    };
  }
}

/** Steps a paragraph or heading can be indented: each is 40 pixels in mail (`toStoredHtml`). */
export const MAX_INDENT = 4;

/** A paragraph's or heading's indent, marked `data-indent` (1 to 4) as colours are. */
const Indent = Extension.create({
  name: "indent",
  addGlobalAttributes() {
    return [
      {
        types: ["paragraph", "heading"],
        attributes: {
          indent: {
            default: 0,
            parseHTML: (element: HTMLElement) => Math.min(MAX_INDENT, Number(element.getAttribute("data-indent")) || 0),
            renderHTML: (attributes: Record<string, unknown>) =>
              attributes.indent ? { "data-indent": String(attributes.indent) } : {},
          },
        },
      },
    ];
  },
  addCommands() {
    const shift =
      (by: 1 | -1) =>
      () =>
      ({ state, tr, dispatch }: { state: Editor["state"]; tr: Editor["state"]["tr"]; dispatch?: unknown }) => {
        let changed = false;
        state.doc.nodesBetween(state.selection.from, state.selection.to, (node, pos) => {
          if (node.type.name !== "paragraph" && node.type.name !== "heading") return;
          // In a list, items go a level down or up instead.
          if (state.doc.resolve(pos).parent.type.name === "listItem") return;
          const indent = Math.max(0, Math.min(MAX_INDENT, (Number(node.attrs.indent) || 0) + by));
          if (indent === node.attrs.indent) return;
          if (dispatch) tr.setNodeMarkup(pos, undefined, { ...node.attrs, indent });
          changed = true;
        });
        return changed;
      };
    return { indent: shift(1), outdent: shift(-1) };
  },
});

/**
 * The `type="cite"` a quoted message carries, kept as the editor holds it. A
 * reader folds that quote under the reply (fold_quotes); a quote written here
 * has no mark, and stays open. The editor's quote node keeps no attributes of
 * its own, so without this the mark is dropped on the way in, and the message
 * under a reply goes out unmarked.
 */
const Cited = Extension.create({
  name: "cited",
  addGlobalAttributes() {
    return [
      {
        types: ["blockquote"],
        attributes: {
          cited: {
            default: false,
            parseHTML: (element: HTMLElement) => element.getAttribute("type") === "cite",
            renderHTML: (attributes: Record<string, unknown>) => (attributes.cited ? { type: "cite" } : {}),
          },
        },
      },
    ];
  },
});

/** Fonts and sizes offered, as the daemon lets them through (`sanitize_outgoing`); none is the reader's own. */
const FONTS = [
  // The families are the ones styles.css gives each font in the message (`[data-font]`).
  { value: "sans", label: t("Sans serif"), family: "Arial, Helvetica, sans-serif" },
  { value: "serif", label: t("Serif"), family: 'Georgia, "Times New Roman", serif' },
  { value: "mono", label: t("Fixed width"), family: '"Courier New", Courier, monospace' },
];
const SIZES = [
  { value: "small", label: t("Small") },
  { value: "large", label: t("Large") },
  { value: "huge", label: t("Huge") },
];

/** Text colours and highlights offered, as the daemon lets them through (`sanitize_outgoing`). */
const TEXT_COLOURS = [
  { name: "Red", value: "#c62828" },
  { name: "Orange", value: "#e65100" },
  { name: "Green", value: "#2e7d32" },
  { name: "Blue", value: "#1565c0" },
  { name: "Purple", value: "#6a1b9a" },
  { name: "Grey", value: "#616161" },
];
const HIGHLIGHTS = [
  { name: "Yellow", value: "#fff59d" },
  { name: "Green", value: "#c8e6c9" },
  { name: "Blue", value: "#bbdefb" },
  { name: "Pink", value: "#f8bbd0" },
  { name: "Orange", value: "#ffe0b2" },
];

/**
 * The message text, with formatting: text styles and headings, bold,
 * italic, underline, strikethrough, colour and highlight, links, lists,
 * quotes and images that can be resized (Tiptap, on ProseMirror). The daemon
 * sanitises what it receives, so this is about writing comfortably, not
 * about safety.
 */
export function RichEditor({
  initial,
  onChange,
  onSend,
  onImages,
  onEditor,
  disabled,
  autofocus,
}: {
  /** HTML to start from. */
  initial: string;
  onChange: (html: string) => void;
  /** Ctrl+Enter sends; Ctrl+Shift+Enter sends and files the conversation as Done. */
  onSend: (done: boolean) => void;
  /** Images pasted: to store, then put in the text (`insertImage`). */
  onImages?: (files: File[]) => void;
  /** The editor, once there, for what the composer puts in it. */
  onEditor?: (editor: Editor) => void;
  disabled: boolean;
  autofocus: boolean;
}) {
  // The latest callbacks, for the editor's long-lived handlers.
  const send = useRef(onSend);
  send.current = onSend;
  const images = useRef(onImages);
  images.current = onImages;
  // The editor, for its own keys: they reach it before it is in a variable (see
  // handleKeyDown), and the plain paste needs its commands (paste.ts).
  const self = useRef<Editor | null>(null);
  // This text's right-click menu is open: its plain paste is meant for it even
  // if the page says it has no focus, as a page can while a system menu is up.
  const menuOpen = useRef(false);
  const editor = useEditor({
    extensions: [
      StarterKit.configure({
        heading: { levels: [1, 2, 3] },
        codeBlock: false,
        link: {
          openOnClick: false,
          autolink: true,
          defaultProtocol: "https",
          protocols: ["http", "https", "mailto"],
        },
      }),
      InlineImage,
      Colours,
      Indent,
      Cited,
      // Simple tables: a header row, then rows; columns keep their own widths.
      Table.configure({ resizable: false }),
      TableRow,
      TableHeader,
      TableCell,
    ],
    content: initial,
    injectCSS: false,
    editable: !disabled,
    autofocus: autofocus ? "start" : false,
    editorProps: {
      handleDOMEvents: {
        // The text's right-click menu is the system's, from Rust (menu.rs): an
        // HTML one cannot cut or paste. The text takes the focus first — on
        // Windows a right-click does not give it — so the system's paste lands
        // here, and not in the field the cursor was in before.
        contextmenu: (view, event) => {
          if (!view.editable) return false;
          event.preventDefault();
          view.focus();
          menuOpen.current = true;
          void showEditorMenu().then(() => {
            menuOpen.current = false;
          });
          return true;
        },
      },
      // Send's keys (Cmd/Ctrl+Enter, with Shift and Done, unless changed) and
      // the plain paste's (Cmd/Ctrl+Shift+V) before the editor's own: a line
      // break would otherwise take Cmd/Ctrl+Enter.
      handleKeyDown: (_view, event) => {
        if (composing(event)) return false;
        const command = commandOf(event, ["pasteText", "send", "sendDone"]);
        if (command === null) return false;
        if (command === "pasteText") {
          if (self.current) void pasteFromClipboard(self.current);
          return true;
        }
        send.current(command === "sendDone");
        return true;
      },
      attributes: { class: "compose-body", "aria-label": t("Message"), role: "textbox", "aria-multiline": "true" },
      // Pasted images are stored first: the editor shows them once they are.
      handlePaste: (_view, event) => {
        const files = [...(event.clipboardData?.files ?? [])].filter((file) => IMAGE_TYPES.includes(file.type));
        if (files.length === 0 || !images.current) return false;
        images.current(files);
        return true;
      },
    },
    onUpdate: ({ editor }) => onChange(editor.getHTML()),
  });
  self.current = editor;
  const active = useEditorState({
    editor,
    selector: ({ editor }) => ({
      bold: editor?.isActive("bold") ?? false,
      italic: editor?.isActive("italic") ?? false,
      underline: editor?.isActive("underline") ?? false,
      strike: editor?.isActive("strike") ?? false,
      link: editor?.isActive("link") ?? false,
      bullets: editor?.isActive("bulletList") ?? false,
      numbers: editor?.isActive("orderedList") ?? false,
      quote: editor?.isActive("blockquote") ?? false,
      heading: ([1, 2, 3] as const).find((level) => editor?.isActive("heading", { level })) ?? 0,
      colour: (editor?.getAttributes("textStyle").colour as string | undefined) ?? null,
      highlight: (editor?.getAttributes("textStyle").highlight as string | undefined) ?? null,
      font: (editor?.getAttributes("textStyle").font as string | undefined) ?? "",
      size: (editor?.getAttributes("textStyle").size as string | undefined) ?? "",
      table: editor?.isActive("table") ?? false,
      listItem: editor?.isActive("listItem") ?? false,
    }),
  });
  const [linking, setLinking] = useState<string | null>(null);
  // Which row of swatches is open, if one is.
  const [swatches, setSwatches] = useState<"colour" | "highlight" | null>(null);
  useEffect(() => {
    if (editor) onEditor?.(editor);
  }, [editor, onEditor]);
  // The Edit menu (macOS) takes ⌘⇧V itself for the plain paste: the word comes
  // from Rust (menu.rs), and the page never sees that key.
  useEffect(() => {
    let stop: (() => void) | null = null;
    void listen("paste-plain", () => {
      // As a menu does for a text view, the one that has the focus: the key is
      // taken whatever field the cursor is in, and the subject is not the text.
      // Its own right-click menu asks for this text in particular.
      const editor = self.current;
      if (editor && (editor.view.hasFocus() || menuOpen.current)) void pasteFromClipboard(editor);
    })
      .then((unlisten) => {
        stop = unlisten;
      })
      .catch(() => undefined);
    return () => stop?.();
  }, []);

  if (!editor) return null;
  const chain = () => editor.chain().focus();
  const button = (label: ReactNode, pressed: boolean, run: () => void, title: string) => (
    <button type="button" aria-pressed={pressed} aria-label={title} title={title} onClick={run} disabled={disabled}>
      {label}
    </button>
  );
  const applyLink = () => {
    const url = (linking ?? "").trim();
    if (url) {
      chain().extendMarkRange("link").setLink({ href: /^[a-z]+:/i.test(url) ? url : `https://${url}` }).run();
    } else {
      chain().extendMarkRange("link").unsetLink().run();
    }
    setLinking(null);
  };

  return (
    <div className="rich-editor">
      <div className="format-bar small" role="toolbar" aria-label={t("Formatting")}>
        <Select
          className="text-style"
          label={t("Text style")}
          title={t("Text style")}
          disabled={disabled}
          value={active?.heading ?? 0}
          options={[
            { id: 0, label: t("Text") },
            { id: 1, label: t("Title") },
            { id: 2, label: t("Heading") },
            { id: 3, label: t("Subheading") },
          ]}
          onChange={(level) => {
            if (level === 1 || level === 2 || level === 3) chain().setHeading({ level }).run();
            else chain().setParagraph().run();
          }}
        />
        <Select
          className="text-font"
          label={t("Font")}
          title={t("Font")}
          disabled={disabled}
          value={active?.font ?? ""}
          options={[{ id: "", label: t("Font") }, ...FONTS.map((font) => ({ id: font.value, label: font.label, font: font.family }))]}
          onChange={(font) => chain().setMark("textStyle", { font: font || null }).removeEmptyTextStyle().run()}
        />
        <Select
          className="text-size"
          label={t("Text size")}
          title={t("Text size")}
          disabled={disabled}
          value={active?.size ?? ""}
          options={[{ id: "", label: t("Normal") }, ...SIZES.map((size) => ({ id: size.value, label: size.label }))]}
          onChange={(size) => chain().setMark("textStyle", { size: size || null }).removeEmptyTextStyle().run()}
        />
        <span className="format-sep" />
        {button("B", active?.bold ?? false, () => chain().toggleBold().run(), t("Bold"))}
        {button("I", active?.italic ?? false, () => chain().toggleItalic().run(), t("Italic"))}
        {button("U", active?.underline ?? false, () => chain().toggleUnderline().run(), t("Underline"))}
        {button("S", active?.strike ?? false, () => chain().toggleStrike().run(), t("Strikethrough"))}
        <span className="format-sep" />
        <button
          type="button"
          className="colour-button"
          aria-pressed={swatches === "colour"}
          aria-label={t("Text colour")}
          title={t("Text colour")}
          disabled={disabled}
          onClick={() => setSwatches(swatches === "colour" ? null : "colour")}
        >
          {t("A")}<span className="colour-bar" style={{ background: active?.colour ?? "currentColor" }} />
        </button>
        <button
          type="button"
          className="colour-button"
          aria-pressed={swatches === "highlight"}
          aria-label={t("Highlight")}
          title={t("Highlight")}
          disabled={disabled}
          onClick={() => setSwatches(swatches === "highlight" ? null : "highlight")}
        >
          <span className="highlight-mark" style={active?.highlight ? { background: active.highlight } : undefined}>
            ab
          </span>
        </button>
        {swatches !== null && (
          // One row of colours; picking one (or none) closes it.
          <span
            className="swatches"
            role="group"
            aria-label={swatches === "colour" ? t("Text colours") : t("Highlights")}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                setSwatches(null);
              }
            }}
          >
            {(swatches === "colour" ? TEXT_COLOURS : HIGHLIGHTS).map((swatch) => (
              <button
                key={swatch.value}
                type="button"
                className="swatch"
                aria-label={swatch.name}
                title={swatch.name}
                aria-pressed={(swatches === "colour" ? active?.colour : active?.highlight) === swatch.value}
                style={{ background: swatch.value }}
                onClick={() => {
                  chain().setMark("textStyle", { [swatches]: swatch.value }).run();
                  setSwatches(null);
                }}
              />
            ))}
            <button
              type="button"
              onClick={() => {
                chain().setMark("textStyle", { [swatches]: null }).removeEmptyTextStyle().run();
                setSwatches(null);
              }}
            >
              {swatches === "colour" ? t("Default") : t("None")}
            </button>
          </span>
        )}
        <span className="format-sep" />
        {button(
          <Icon name="link" size={16} />,
          active?.link ?? false,
          () => setLinking(editor.getAttributes("link").href ?? ""),
          t("Add or change a link"),
        )}
        {button(<Icon name="bullets" size={16} />, active?.bullets ?? false, () => chain().toggleBulletList().run(), t("Bulleted list"))}
        {button(<Icon name="numbers" size={16} />, active?.numbers ?? false, () => chain().toggleOrderedList().run(), t("Numbered list"))}
        {button(<Icon name="quote" size={16} />, active?.quote ?? false, () => chain().toggleBlockquote().run(), t("Quote"))}
        <span className="format-sep" />
        {button(<Icon name="indentLess" size={16} />, false, () => (active?.listItem ? chain().liftListItem("listItem").run() : chain().outdent().run()), t("Indent less"))}
        {button(<Icon name="indentMore" size={16} />, false, () => (active?.listItem ? chain().sinkListItem("listItem").run() : chain().indent().run()), t("Indent more"))}
        {button(<Icon name="table" size={16} />, active?.table ?? false, () => chain().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run(), t("Insert a table"))}
        {button(<Icon name="clearFormat" size={16} />, false, () => chain().unsetAllMarks().clearNodes().run(), t("Clear formatting"))}
        {active?.table && (
          <span className="table-tools" role="group" aria-label={t("Table")}>
            {button(t("+ Row"), false, () => chain().addRowAfter().run(), t("Add a row below"))}
            {button(t("+ Column"), false, () => chain().addColumnAfter().run(), t("Add a column to the right"))}
            {button(t("− Row"), false, () => chain().deleteRow().run(), t("Delete this row"))}
            {button(t("− Column"), false, () => chain().deleteColumn().run(), t("Delete this column"))}
            {button(t("No table"), false, () => chain().deleteTable().run(), t("Delete the table"))}
          </span>
        )}
        {linking !== null && (
          <span className="link-input">
            <input
              autoFocus
              value={linking}
              placeholder="https://…"
              aria-label={t("Link address")}
              onChange={(event) => setLinking(event.target.value)}
              onCompositionEnd={compositionEnd}
              onKeyDown={(event) => {
                if (composing(event.nativeEvent)) return;
                if (event.key === "Enter") {
                  event.preventDefault();
                  applyLink();
                } else if (event.key === "Escape") {
                  event.preventDefault();
                  event.stopPropagation();
                  setLinking(null);
                }
              }}
            />
            <button type="button" onClick={applyLink}>
              {linking.trim() ? t("Apply") : t("Remove")}
            </button>
          </span>
        )}
      </div>
      <EditorContent editor={editor} />
    </div>
  );
}
