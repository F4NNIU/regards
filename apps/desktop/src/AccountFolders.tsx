import { useCallback, useEffect, useState } from "react";
import {
  type AccountSummary,
  type FiledRole,
  type MailboxRoleView,
  type MailboxSummary,
  folderRoles,
  listMailboxes,
  makeFolderRole,
  setFolderRole,
} from "./accounts";
import { useChanges } from "./changes";
import { serviceError } from "./i18n-daemon";
import { t } from "./i18n";
import { Icon } from "./icons";
import { Select } from "./SettingsControls";
import { ROLE_ICONS, ROLE_LABELS } from "./views";

/** What the account cannot do while it has no folder for a role. */
const WITHOUT: Record<FiledRole, string> = {
  sent: t("Regards asks the server again each time you send a message."),
  drafts: t("Until then, your drafts stay on this computer."),
  trash: t("Until then, messages cannot be moved to the trash."),
  archive: t("Until then, messages cannot be archived."),
  junk: t("Until then, messages cannot be marked as junk."),
};

/** "there is …" → "There is …". */
const sentence = (text: string) => text.charAt(0).toLocaleUpperCase() + text.slice(1);

/** A folder's whole path, as the server names it ("Clients/Archives"). */
function path(folder: MailboxSummary): string {
  return folder.delimiter ? folder.name.split(folder.delimiter).join("/") : folder.name;
}

/**
 * Settings › Accounts › Details › Folders: where the account's sent mail,
 * drafts, trash, archive and junk go on the server. Regards finds them, and
 * makes the missing ones; the person can choose another folder for each.
 */
export function AccountFolders({ account }: { account: AccountSummary }) {
  const [roles, setRoles] = useState<MailboxRoleView[] | null>(null);
  const [folders, setFolders] = useState<MailboxSummary[]>([]);
  const [busy, setBusy] = useState<FiledRole | null>(null);
  const [error, setError] = useState<string | null>(null);
  const read = useCallback(() => {
    Promise.all([folderRoles(account.id), listMailboxes(account.id)]).then(
      ([view, list]) => {
        setRoles(view.roles);
        setFolders(list.mailboxes);
      },
      (failure: unknown) => setError(serviceError(String(failure))),
    );
  }, [account.id]);
  useEffect(read, [read]);
  useChanges(read);

  const act = async (role: FiledRole, run: () => Promise<{ roles: MailboxRoleView[] }>) => {
    setBusy(role);
    setError(null);
    try {
      setRoles((await run()).roles);
      read();
    } catch (failure) {
      setError(serviceError(String(failure)));
    } finally {
      setBusy(null);
    }
  };

  if (!roles) return error ? <p className="small error">{error}</p> : null;
  const named = (id: number | null) => {
    const folder = folders.find((one) => one.id === id);
    return folder ? path(folder) : null;
  };

  return (
    <section className="account-folders" aria-label={t("Folders")}>
      <div>
        <h4 className="settings-subhead">{t("Folders")}</h4>
        <p className="muted small">{t("Where Regards files this account's mail on the server. The ones it lacked were made.")}</p>
      </div>
      <div className="folder-roles">
        {roles.map((view) => {
          const label = ROLE_LABELS[view.role];
          // Its own folders that can hold mail and are not the inbox or another role's.
          const options: { id: number | string; label: string }[] = folders
            .filter((folder) => folder.selectable && folder.role !== "inbox" && (folder.role === null || folder.id === view.mailbox_id))
            .map((folder) => ({ id: folder.id, label: path(folder) }));
          if (view.chosen) {
            const own = named(view.automatic);
            options.unshift({ id: "auto", label: own ? t("Regards's choice: {folder}", { folder: own }) : t("Regards's choice") });
          }
          if (view.mailbox_id === null && !view.refusal) options.unshift({ id: "make", label: t("Make it on the server") });
          const reply = view.refusal ? /^CREATE failed: (.*)$/s.exec(view.refusal)?.[1] : undefined;
          return (
            <div className="folder-role-row" key={view.role}>
              <span className="folder-role">
                {/* Archive is a check mark, as in the sidebar's folders. */}
                <Icon name={view.role === "archive" ? "check" : ROLE_ICONS[view.role]} size={16} />
                {label}
              </span>
              <Select<number | string>
                value={view.mailbox_id ?? "none"}
                options={options}
                placeholder={t("None")}
                label={t("Folder for {role}", { role: label })}
                disabled={busy !== null}
                onChange={(chosen) =>
                  void act(view.role, () =>
                    chosen === "make"
                      ? makeFolderRole(account.id, view.role)
                      : setFolderRole(account.id, view.role, chosen === "auto" ? null : Number(chosen)),
                  )
                }
              />
              {view.refusal && (
                <div className="contacts-warn folder-warn" role="status">
                  <Icon name="alert" size={18} />
                  <div>
                    <strong>{reply !== undefined ? t("The server would not make this folder.") : t("Regards could not make this folder.")}</strong>
                    <span>
                      {reply !== undefined ? t("It answered: “{reply}”.", { reply }) : `${sentence(serviceError(view.refusal))}.`}{" "}
                      {WITHOUT[view.role]}
                    </span>
                    <span>
                      <button
                        type="button"
                        className="btn small soft"
                        disabled={busy !== null}
                        onClick={() => void act(view.role, () => makeFolderRole(account.id, view.role))}
                      >
                        {busy === view.role ? t("Asking…") : t("Try again")}
                      </button>
                    </span>
                  </div>
                </div>
              )}
            </div>
          );
        })}
      </div>
      {error && (
        <p className="small error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
