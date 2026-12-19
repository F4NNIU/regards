# Recipient chips moved between To, Cc and Bcc

How a recipient chip travels from one address field to another, and within its
own field, in the composer. **Section 5 is the part worth keeping**: each trap
there cost a bug, and a rewrite that does not know why will fall into it again.

## 1. Why

Before this, the only way to move a recipient from To to Cc was to delete the
chip and type the address again, losing the contact and the display name it
carried.

A chip now goes where it is dragged, and `Ctrl`/`Cmd` with `Left` or `Right`
does the same from the keyboard.

**Constraint**: front end only. A field's text (`Name <address>, …`) stays the
single source of truth; drafts, IPC, the daemon and the protocol are untouched.

## 2. Terms

| Term | Meaning |
|---|---|
| chip | one confirmed recipient in a field: a name or address, and a × |
| field | one of To, Cc, Bcc — `to` / `cc` / `bcc` |
| identity | what a chip is, from `recipientKey()`: the lowercased address, else the name, else the formatted text |
| ghost | the copy of the chip that follows the pointer while it is held |
| drop | the field under the pointer, and the place among its chips |

## 3. Behaviour

### 3.1 Dragging

- A chip goes with the pointer once it has moved more than **5px**. Below that
  it stays a click, or the first half of the double click that edits it.
- Any field is a source and any other a target; a chip also reorders within
  its own field.
- While carried, a ghost follows the pointer, the field under it is marked, and
  a line shows where the chip would land.
- Let go, the chip **moves**: it leaves its field and is written into the other.
  Called off (Escape, the window going away, the system taking the gesture),
  nothing changes.

### 3.2 Cc and Bcc

- Picking a chip up shows Cc and Bcc at once, so every field is somewhere to
  drop.
- They stay shown afterwards; folding them back is the reader's to do.

### 3.3 The keyboard

- `Ctrl`/`Cmd` + `Left` or `Right` moves the focused chip one field that way.
- The order is `to → cc → bcc`, and the ends do not wrap.
- The focus follows the person to the field it went to: the chip it was has
  gone with the render, and the keyboard would be left with nothing.

### 3.4 Edge rules

1. **Same person twice**: the chip leaves its field, and the target keeps the
   one it has — the net effect is one.
2. **Text not yet a chip**: a field's uncommitted text becomes chips, as it does
   when the field is left, and takes part in the move like any other.
3. **Invalid address**: a chip holding one moves like any other.
4. **While sending** (`draft.sending`, or busy): no chip is picked up.
5. **Files**: a file dropped from the system is still an attachment; a chip's
   drag must not raise "Drop to attach", and must attach nothing.

### 3.5 Kept as it was

Enter or Tab takes a suggestion; a comma, a semicolon or a space after a whole
address makes a chip; Backspace on an empty field goes to the last chip and
removes it; the arrows go from chip to chip; Delete removes; Enter or a double
click edits; Shift+Delete or the × stops suggesting someone; a pasted list
becomes chips.

## 4. Not done here

Dragging out of the suggestion list, long-press on touch, dragging between two
composer windows, and copying with a modifier (a drag only moves).

## 5. Traps ★

### 5.1 Not HTML5 drag and drop

The first attempt used `draggable` with a custom MIME type. It worked in the
browser preview and did nothing in the built app: no field lit up, nothing
dropped, and the cursor showed a "+".

Wry, the webview layer under Tauri, installs its own native drag-drop handler
and answers every drag itself, so `dragover` and `drop` never reach the page.
On macOS it returns `NSDragOperation::Copy` — that "+". The browser preview has
no Wry, which is why it looked fine there.

**So**: chips are dragged with Pointer Events (`pointerdown`, `pointermove`,
`pointerup`), never creating a native drag session.

### 5.2 The ghost is moved with the pointer, not in a frame

A later change put the ghost's position in a `requestAnimationFrame` callback.
In the built app the chip still moved between fields, but the ghost stayed where
the drag began.

WebKit throttles frames during a drag, so a ghost updated only in a frame lags
behind or stops. That the move still landed correctly — the place is worked out
again on release — hid the fault.

**So**: every `pointermove` writes the ghost's `transform`. Frames are used for
the place only, which reads the layout and would thrash it if done per move.

### 5.3 A drag with no path is not a file drop

Wry reports the webview's own drags — a chip, a selection, a link — to Tauri's
drop handler too, with no path in them. The handler used to announce every one,
so dragging a chip raised the "Drop to attach" overlay and ran an attachment
pass over nothing.

**So**: `drops.rs` has `has_files(paths)`; `Enter` announces `over` only when
there are paths, and `Drop` returns on an empty list. The composer also ignores
a `files_dropped` payload with no files, as a second line of defence.

### 5.4 One session, cleared whatever happens

Holding "which chip is being dragged" as an index in each field's own state, and
clearing it on the chip's `dragend`, left a field marked as dragging after a
cross-field drop: the source chip had been unmounted, so the event went to a
node no longer in the document. A chip typed later, at that index, came out
dimmed.

**So**: no index in any field's state. The composer holds one session in
`useRecipientDrag()`; a field's chip is marked as carried by its identity, not
its place; `dispose()` clears the ghost, the listeners and the mark, and is
idempotent. The session lives in a hook so that "one at a time, always cleared"
follows from its lifetime rather than from every caller remembering.

### 5.5 Finding the place: the whole stack, and the drag region

`elementFromPoint` gives the topmost element only: a ghost, a suggestion list or
the "Cc" label is enough to break the lookup. `document.elementsFromPoint()`
gives the whole stack; the ghost (`[data-drag-ghost]`) is skipped, and the first
element that resolves to a field wins. A point on the label, or past a line's
last chip, belongs to the field beside it.

`data-tauri-drag-region` takes a value in Tauri 2.12 (`tauri/src/window/scripts/drag.js`):
bare or `"true"` drags the window only when that element itself is pressed,
`"deep"` drags it from anywhere within, and `"false"` stops it there and for
ancestors. The address lines are not in a drag region today (the composer's
`drag-band` is a positioned sibling), and are marked `="false"` anyway: should
the header ever wrap them, dragging a chip cannot become dragging the window.

### 5.6 Nothing is prevented on `pointerdown`

Preventing the default of `pointerdown` takes the click with it, and the × and
the double click with that. The browser is kept out by CSS instead:
`user-select`, `-webkit-user-drag` and `touch-action` on the chip.

### 5.7 The button can be gone before the drag starts

Press a chip, leave the window, release out there: no `pointerup` ever arrives,
so the wait stays. A `pointermove` past 5px would then start a drag no button is
behind, and nothing would end it. `awaitDrag()` (pointerDrag.ts) reads `buttons & 1` and stops on a
pointer that only hovers, before it measures the distance.

## 6. Modules

```
AddressInput.tsx      the chip's pointerdown (awaitDrag: the 5px threshold), the keys, what a drag looks like
        │ onDragBegin(drag, chip, event)
        ▼
useRecipientDrag.ts   one session, the ghost's copy, a place turned into one onDrop, cleared on unmount
        │ recipientDragSession({…})
        ▼
recipientDrag.ts      fieldAt / dropIndexAt / sameDrop, and the session for a chip
        │ pointerDragSession({…, same: sameDrop})
        ▼
pointerDrag.ts        the session: ghost, frames, Escape, scroll, clearing; awaitDrag() before it
        │
        ▼
recipientMoves.ts     moveRecipient(): the fields' text, written anew
```

| File | What it holds |
|---|---|
| `recipientMoves.ts` | `RecipientField`, `RecipientFields`, `RecipientDrag`, `recipientKey()`, `moveRecipient()`, `RECIPIENT_ORDER`. |
| `recipientDrag.ts` | `fieldAt()` (the element stack), `dropIndexAt()` (by line), `sameDrop()`, `recipientDragSession()`. |
| `pointerDrag.ts` | `pointerDragSession()`: the ghost moved on every `pointermove`, the place found once a frame (and again on scroll), found again on release, Escape, `pointercancel`, window blur, one `dispose()`. `awaitDrag()`: 5px with the button still down. Account cards and rows are dragged with the same two (`useAccountDrag.ts`). |
| `useRecipientDrag.ts` | `active` (the drag and its place), `begin()`: copies the chip into a ghost, opens one session, hands the place to `onDrop`; `dispose()` on unmount. |
| `AddressInput.tsx` | `pickUp()`: left button, not the ×, then `awaitDrag()`: 5px before `onDragBegin`, and nothing starts on a pointer with no button behind it. `chipKeys()`: `Mod`+arrows. `.dragging` / `.drop-target` / the landing line, from `activeDrag`. |
| `Composer.tsx` | `useRecipientDrag()`; `move()` writes the three fields in one `setFields`, and nothing when `moveRecipient()` gives `null`; picking up and the keyboard both show Cc and Bcc; the focus goes back to the person after a keyboard move; the move is announced. |
| `styles.css` | the chip's `cursor: grab`, `touch-action`, `user-select`, `-webkit-user-drag`; `.dragging`, `.ghost`, `.drop-target` and the landing line — a tint and the line only, never the height of `.address-line`, or the chips shift under the pointer. |
| `i18n-fr.ts`, `i18n-zh.ts` | `"{person} moved to {field}."`; the two tables must hold the same keys (a test checks). |
| `src-tauri/src/drops.rs` | `has_files()`. |

## 7. Contract

```ts
// recipientMoves.ts
type RecipientField = "to" | "cc" | "bcc";
type RecipientFields = Record<RecipientField, string>;
interface RecipientDrag {
  from: RecipientField;
  identity: string;   // recipientKey(person)
}
function recipientKey(person: Person): string;
function moveRecipient(fields, drag, to, index?): RecipientFields | null;

// recipientDrag.ts
interface RecipientDrop { field: RecipientField; index: number }
interface RecipientDragSession {
  move(event: PointerEvent): void;
  up(event: PointerEvent): void;
  dispose(): void;                     // Escape, pointercancel and blur all come here
}
function recipientDragSession({
  pointerId, start, ghost, grab, targetAt, onTarget, onDrop, onEnd,
  raf?, caf?,                          // stood in for in tests
}): RecipientDragSession;
```

`AddressInput` reports a `RecipientDrag` → `useRecipientDrag` opens a session →
the place is a `{field, index}` → release calls `moveRecipient()` → the fields'
new text → one `setFields` → the existing 800ms autosave.

- `moveRecipient` parses each field's whole text, so uncommitted text becomes a
  chip; the source loses one match, the target keeps one per identity.
- It returns `null` when nothing changes (put back where it was, or moved to the
  field it is in by the keyboard): the composer then neither `setFields` nor
  announces, so no autosave and no redraw.
- One drag makes one `setFields`, never two autosaves.
- The session owns its window listeners; `dispose()` is idempotent;
  `pointercancel` and a `blur` on the window call the drag off rather than
  dropping.
- `index` is the position of `[data-chip-index]`, which is the index in
  `parseRecipients()` of the field's committed text; uncommitted text sorts last,
  so the two agree.

## 8. Tests

| File | Covers |
|---|---|
| `recipientMoves.test.ts` | the four directions, within a field both ways (the `index - 1` case), put back → `null`, the same address already there, uncommitted text, an invalid chip, an identity that is not there → `null`, an index out of range. |
| `recipientDrag.test.ts` | `dropIndexAt` (one line, two lines, the gap between them, before the first, past the last, an empty field), `sameDrop`, `fieldAt` (ghost skipped, the label counts, outside any field); the session: **a rAF that never calls back, and the ghost's transform already written by `move()`** (the 5.2 regression), the place found on release between two frames, `pointercancel` dropping nothing, Escape cancelling and `defaultPrevented`, `dispose` twice, events after `dispose`. |
| `AddressInput.screen.test.tsx` | 3px does not start, 8px does, a press on the × does not, a right button does not, a pointer with no button behind it does not, `movable={false}` does not, `Mod`+arrows call `onMove` and stop at the ends, plain arrows still move the focus, a double click still edits, and what a drag looks like. |
| `useRecipientDrag.test.tsx` | `begin` puts a ghost in the body with a `transform`, the copy has no ×, `movable={false}` starts nothing; the ghost and the body's class go on release and on unmount. |
| `drops.rs` tests | `only_a_drag_with_paths_carries_files`. |

jsdom has a real `PointerEvent`, but no `elementsFromPoint` (injected) and no
layout (`getBoundingClientRect` is zero, so each chip's is replaced). **These
tests cover the event logic; how the drag feels, and what WebKit does, need the
built app.**

## 9. What to check by hand, in the built app

- [ ] To→Bcc, Bcc→To and the rest: the ghost keeps up with the pointer, and the
      cursor is no longer a "+"
- [ ] the field is marked and the landing line is where the chip will go
- [ ] with Cc and Bcc folded, picking a chip up shows them, and they stay shown
- [ ] within one field, the same address twice, uncommitted text, an invalid chip
- [ ] click, double click, × and `Mod`+arrows all still work; after a keyboard
      move the focus is on the same person
- [ ] a chip typed after a drag is not dimmed
- [ ] dragging a chip raises no "Drop to attach", and a file dropped on the text
      is still an attachment or an inline image
- [ ] nothing is picked up while sending; Escape cancels without closing the
      window; letting go outside the window leaves nothing behind, and moving
      the pointer back in afterwards picks nothing up
- [ ] holding a chip does not move the window

Automated: `npm test`, `npm run typecheck`, `npm run build`, and
`cargo test -p regards-desktop drops::tests`.
