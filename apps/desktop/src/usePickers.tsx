import { type ReactNode, useCallback, useState } from "react";
import type { Anchor, MenuEntry, MenuRequest } from "./Menu";
import { getPrefs } from "./prefs";
import { type TimeOption, presets, reminderPresets, sendPresets, snoozeAlert, timeHint, timeOptionEntry } from "./snooze";
import { type Template, type Written, listTemplates, saveWritten } from "./templates";
import { TimePicker } from "./TimePicker";
import { TYPED_TIME_HINT, typedTimeEntries } from "./typedTime";
import { t } from "./i18n";

type Picking = { title: string; confirm: string; initial: number; resolve: (time: number | null) => void };
type Choice = { label: string; until: number | "someday" };

const onlyTime = (time: number | "someday" | null) => (typeof time === "number" ? time : null);

/** Whether there is any text in it: read as a page would be, but never shown, so nothing in it runs. */
const hasWords = (html: string) => Boolean(new DOMParser().parseFromString(html, "text/html").body.textContent?.trim());

/**
 * The palette pages that ask for a time, the same in every window. Each
 * resolves to what was picked, or null when dismissed. `timePicker` is the
 * window for any other date: draw it where the menus are.
 */
export function useTimePickers(setMenu: (request: MenuRequest) => void): {
  pickSnooze: () => Promise<{ until: number | "someday"; quiet: boolean } | null>;
  pickReminder: () => Promise<number | null>;
  pickSendTime: () => Promise<number | null>;
  timePicker: ReactNode;
} {
  const [picking, setPicking] = useState<Picking | null>(null);
  /** A palette page of times, with a way to pick any date; `option`: a switch under them, read once a time is picked. */
  const pickTime = useCallback(
    (title: string, confirm: string, choices: Choice[], option?: TimeOption) =>
      new Promise<number | "someday" | null>((resolve) => {
        const show = () =>
          setMenu({
            anchor: { x: 0, y: 0 },
            variant: "palette",
            title,
            label: title,
            filter: TYPED_TIME_HINT,
            typed: (query) => typedTimeEntries(query, resolve),
            entries: [
              ...choices.map((choice) => ({
                label: choice.label,
                icon: "clock" as const,
                hint: timeHint(choice.until),
                onSelect: () => resolve(choice.until),
              })),
              "separator" as const,
              {
                label: t("Pick a date and time…"),
                icon: "plus" as const,
                onSelect: () => setPicking({ title, confirm, initial: Date.now() + 24 * 3600_000, resolve }),
              },
              ...(option ? [timeOptionEntry(option, show)] : []),
            ],
            onDismiss: () => resolve(null),
          });
        show();
      }),
    [setMenu],
  );
  // A snooze comes back with an alert, or quietly (still unread, in the inbox).
  const pickSnooze = useCallback(() => {
    const alert = snoozeAlert();
    return pickTime(t("Snooze until"), t("Snooze"), presets(new Date(), getPrefs().snoozePresets), alert).then((until) =>
      until === null ? null : { until, quiet: !alert.on },
    );
  }, [pickTime]);
  const pickReminder = useCallback(
    () => pickTime(t("Remind me if no reply by"), t("Remind me"), reminderPresets(new Date(), getPrefs().reminderPresets)).then(onlyTime),
    [pickTime],
  );
  const pickSendTime = useCallback(
    () => pickTime(t("Send at"), t("Schedule"), sendPresets(new Date(), getPrefs().sendPresets)).then(onlyTime),
    [pickTime],
  );
  const timePicker = picking && (
    <TimePicker
      title={picking.title}
      confirm={picking.confirm}
      initial={picking.initial}
      onAnswer={(time) => {
        picking.resolve(time);
        setPicking(null);
      }}
    />
  );
  return { pickSnooze, pickReminder, pickSendTime, timePicker };
}

/**
 * A palette page of templates to start from, by name, and a way to keep what
 * is written as one (named after its subject; renamed in Settings). `onEdit`
 * opens them in Settings: only the main window has it.
 */
export function useTemplatePicker(
  setMenu: (request: MenuRequest) => void,
  onSaved: (template: Template) => void,
  onFailed: (error: unknown) => void,
  onEdit?: () => void,
): (anchor: Anchor, written: Written) => Promise<Template | null> {
  return useCallback(
    async (_anchor, written) => {
      const templates = await listTemplates();
      return new Promise<Template | null>((resolve) => {
        const hasText = hasWords(written.html);
        const name = written.subject.trim() || t("Untitled");
        const others: MenuEntry[] = [];
        if (hasText) {
          others.push({
            label: t("Save this message as a template"),
            icon: "plus",
            detail: name,
            onSelect: () => {
              resolve(null);
              saveWritten(name, written).then(onSaved, onFailed);
            },
          });
        }
        if (onEdit) {
          others.push({
            label: templates.length > 0 ? t("Edit templates…") : t("Write a template…"),
            icon: "settings",
            onSelect: () => {
              resolve(null);
              onEdit();
            },
          });
        }
        setMenu({
          anchor: { x: 0, y: 0 },
          variant: "palette",
          title: t("Templates"),
          label: t("Insert a template"),
          filter: t("Type a template's name"),
          entries: [
            ...templates.map(
              (template): MenuEntry => ({
                label: template.name,
                icon: "text",
                detail: template.subject || undefined,
                onSelect: () => resolve(template),
              }),
            ),
            ...(templates.length > 0 && others.length > 0 ? ["separator" as const] : []),
            ...others,
          ],
          onDismiss: () => resolve(null),
        });
      });
    },
    [setMenu, onSaved, onFailed, onEdit],
  );
}
