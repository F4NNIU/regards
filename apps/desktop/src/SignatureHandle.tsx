import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { signatureBlocksIn } from "./compose";
import { Icon } from "./icons";
import { t } from "./i18n";

/** How far right of the signature the pointer still counts as on it: room for the bar. */
const BAR_ROOM = 240;
/** The bar's width before it is measured. */
const BAR_GUESS = 200;

/** Where the text holds the signature, in the first of its `forms` found whole. */
function signatureBlocks(root: Element, forms: string[]): Element[] {
  for (const form of forms) {
    const blocks = signatureBlocksIn(root, form);
    if (blocks.length > 0) return blocks;
  }
  return [];
}

/** The bar's height, and where it goes when there is no room beside the signature: just above it. */
const BAR_ABOVE = 32;
const fitsBeside = (frameRight: number, barWidth: number) => frameRight + 6 + barWidth + 8 <= window.innerWidth;

const same = (a: DOMRect | null, b: DOMRect | null) =>
  a === b || (a !== null && b !== null && a.left === b.left && a.top === b.top && a.width === b.width && a.height === b.height);

/**
 * The signature in a message, under the pointer: a light frame around it and
 * a small bar beside its first line. Its name opens the signature menu, the
 * arrows step to the previous or next signature, × takes it out. Nothing
 * shows elsewhere, nor when the signature was edited (it is no longer found
 * whole).
 */
export function SignatureHandle({
  root,
  forms,
  name,
  onMenu,
  onStep,
  onRemove,
  disabled,
}: {
  /** The editor's element, where the signature is looked for. */
  root: () => Element | null;
  /** The ways the text may hold the signature, as the editor has them (`signatureForms`); none: no signature. */
  forms: string[];
  name: string;
  onMenu: (button: HTMLElement) => void;
  onStep: (by: 1 | -1) => void;
  onRemove: () => void;
  disabled?: boolean;
}) {
  const [frame, setFrame] = useState<DOMRect | null>(null);
  const bar = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (forms.length === 0 || disabled) {
      setFrame(null);
      return;
    }
    const place = (x: number, y: number) => {
      const element = root();
      const blocks = element ? signatureBlocks(element, forms) : [];
      // The text's own extent, not the blocks' full width.
      const rects = blocks.flatMap((block) => {
        const range = document.createRange();
        range.selectNodeContents(block);
        return [...range.getClientRects()].filter((rect) => rect.width > 0);
      });
      if (rects.length === 0) return setFrame(null);
      const left = Math.min(...rects.map((rect) => rect.left)) - 8;
      const top = Math.min(...rects.map((rect) => rect.top)) - 5;
      const right = Math.max(...rects.map((rect) => rect.right)) + 8;
      const bottom = Math.max(...rects.map((rect) => rect.bottom)) + 5;
      const width = bar.current?.offsetWidth ?? BAR_GUESS;
      const on = x >= left && x <= right + BAR_ROOM && y >= (fitsBeside(right, width) ? top : top - BAR_ABOVE) && y <= bottom;
      const next = on || bar.current?.matches(":hover") ? new DOMRect(left, top, right - left, bottom - top) : null;
      // Moving over the same signature keeps the same frame: nothing to draw again.
      setFrame((now) => (same(now, next) ? now : next));
    };
    const move = (event: MouseEvent) => place(event.clientX, event.clientY);
    const away = () => setFrame(null);
    window.addEventListener("mousemove", move);
    window.addEventListener("scroll", away, true);
    document.documentElement.addEventListener("mouseleave", away);
    return () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("scroll", away, true);
      document.documentElement.removeEventListener("mouseleave", away);
    };
  }, [forms, disabled, root]);

  if (!frame) return null;
  // Beside the first line; with no room there (a long line, a narrow window), just above the signature's right end.
  const width = bar.current?.offsetWidth ?? BAR_GUESS;
  const beside = fitsBeside(frame.right, width);
  const barLeft = beside ? frame.right + 6 : Math.max(frame.left, Math.min(frame.right - width, window.innerWidth - width - 8));
  const barTop = beside ? frame.top : frame.top - BAR_ABOVE;
  return createPortal(
    <>
      <div
        className="signature-frame"
        style={{ left: frame.left, top: frame.top, width: frame.width, height: frame.height }}
        aria-hidden="true"
      />
      <div ref={bar} className="signature-bar" style={{ left: barLeft, top: barTop }} role="toolbar" aria-label={t("Signature")}>
        <button type="button" className="signature-step" title={t("Previous signature")} aria-label={t("Previous signature")} onClick={() => onStep(-1)}>
          <Icon name="chevronLeft" size={14} />
        </button>
        <button type="button" className="signature-name" title={t("Signature")} onClick={(event) => onMenu(event.currentTarget)}>
          <Icon name="signature" size={14} />
          <span>{name}</span>
          <Icon name="chevronDown" size={12} />
        </button>
        <button type="button" className="signature-step" title={t("Next signature")} aria-label={t("Next signature")} onClick={() => onStep(1)}>
          <Icon name="chevronRight" size={14} />
        </button>
        <span className="signature-bar-sep" />
        <button type="button" className="signature-step" title={t("No signature")} aria-label={t("No signature")} onClick={onRemove}>
          <Icon name="close" size={13} />
        </button>
      </div>
    </>,
    document.body,
  );
}
