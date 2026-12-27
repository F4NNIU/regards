import { emitTo } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useRef, useState } from "react";
import { Composer } from "./Composer";
import { type SentElsewhere, getDraft } from "./compose";
import { Icon } from "./icons";
import { Menu, type MenuRequest } from "./Menu";
import type { Template } from "./templates";
import { PLATFORM, TitleBar } from "./TitleBar";
import { useTemplatePicker, useTimePickers } from "./usePickers";
import { t } from "./i18n";

/**
 * A message written in a window of its own (Spark's "open in a new
 * window"): the composer alone, full size, with the window's own buttons and
 * its own menus. Sending closes it and the main window shows the undo;
 * closing it keeps the draft, as in the main window.
 */
export function ComposerWindow({ draftId }: { draftId: number }) {
  const [menu, setMenu] = useState<MenuRequest | null>(null);
  // What came of keeping a template: nothing else here shows it.
  const [said, setSaid] = useState<{ text: string; failed: boolean } | null>(null);
  const close = useCallback(() => {
    try {
      void getCurrentWindow().close();
    } catch {
      // The browser preview: a tab of its own.
      window.close();
    }
  }, []);
  // Closed by its frame (or Alt+F4), it saves what was just written first,
  // and stays open when that fails: the composer says why, and how to close anyway.
  const save = useRef<(() => Promise<boolean>) | null>(null);
  useEffect(() => {
    let frame: ReturnType<typeof getCurrentWindow> | null = null;
    try {
      frame = getCurrentWindow();
    } catch {
      return;
    }
    const stop = frame.onCloseRequested(async (event) => {
      if ((await save.current?.().catch(() => false)) === false) event.preventDefault();
    });
    return () => void stop.then((unlisten) => unlisten()).catch(() => {});
  }, []);

  const { pickReminder, pickSendTime, timePicker } = useTimePickers(setMenu);
  const savedTemplate = useCallback((saved: Template) => setSaid({ text: t("Saved as the template “{name}”", { name: saved.name }), failed: false }), []);
  const failed = useCallback((error: unknown) => setSaid({ text: String(error), failed: true }), []);
  // Editing them is in the main window's Settings.
  const pickTemplate = useTemplatePicker(setMenu, savedTemplate, failed);

  // As the main window: on Windows and macOS the page draws the top band, which drags the window.
  const framed = PLATFORM !== "linux";
  return (
    <div className={framed ? "composer-own framed" : "composer-own"}>
      {framed && <div className="drag-band" data-tauri-drag-region aria-hidden="true" />}
      <TitleBar />
      <Composer
        draftId={draftId}
        mode="full"
        onClose={close}
        onQueued={(queued) => {
          // The main window shows the undo, files a reply's conversation, and remembers the account.
          const tell = (sent: SentElsewhere) => emitTo("main", "composer_queued", sent).catch(() => undefined);
          void getDraft(draftId)
            .then(
              (draft) => tell({ queued, accountId: draft.account_id, replyingTo: draft.replying_to }),
              () => tell({ queued }),
            )
            .finally(close);
        }}
        pickSendTime={pickSendTime}
        pickReminder={pickReminder}
        pickTemplate={pickTemplate}
        saveRef={save}
      />
      {menu && <Menu request={menu} onClose={() => setMenu(null)} />}
      {timePicker}
      {said && (
        <div className="dock">
          <div className={said.failed ? "toast error" : "toast"} role={said.failed ? "alert" : "status"}>
            <Icon name={said.failed ? "alert" : "check"} size={16} />
            <span>{said.text}</span>
            <button type="button" onClick={() => setSaid(null)}>
              {t("Done")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
