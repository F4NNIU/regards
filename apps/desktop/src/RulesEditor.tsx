import { type FormEvent, useCallback, useEffect, useMemo, useState } from "react";
import { type MailboxSummary, applyUndo } from "./accounts";
import { Icon } from "./icons";
import { t, tn } from "./i18n";
import { fromService, serviceError } from "./i18n-daemon";
import type { AccountMail } from "./mail";
import { accountLabel, usePrefs } from "./prefs";
import {
  type Rule,
  type RuleCondition,
  type RuleField,
  type RuleMatchMode,
  type RuleOperator,
  type RuleRunResult,
  listRules,
  removeRule,
  reorderRules,
  runRules,
  saveRule,
} from "./rules";
import { Choice, Option, Select, Toggle } from "./SettingsControls";
import { ROLE_LABELS, sortFolders } from "./views";

const FIELDS: { id: RuleField; label: string }[] = [
  { id: "from", label: t("From") },
  { id: "to", label: t("To") },
  { id: "cc", label: t("Cc") },
  { id: "subject", label: t("Subject") },
];

const OPERATORS: { id: RuleOperator; label: string }[] = [
  { id: "contains", label: t("contains") },
  { id: "not_contains", label: t("does not contain") },
  { id: "equals", label: t("is") },
  { id: "starts_with", label: t("starts with") },
  { id: "ends_with", label: t("ends with") },
];

function folderLabel(mailbox: MailboxSummary): string {
  return mailbox.role ? ROLE_LABELS[mailbox.role] : mailbox.name;
}

function fieldLabel(field: RuleField): string {
  return FIELDS.find((entry) => entry.id === field)?.label ?? field;
}

function operatorLabel(op: RuleOperator): string {
  return OPERATORS.find((entry) => entry.id === op)?.label ?? op;
}

function summarizeConditions(rule: Rule): string {
  const sep = rule.match_mode === "all" ? ` ${t("and")} ` : ` ${t("or")} `;
  return rule.conditions
    .map((c, index) => {
      // One sentence: only its first field keeps a capital ("Subject contains … or from …").
      const field = index === 0 ? fieldLabel(c.field) : fieldLabel(c.field).toLocaleLowerCase();
      return t("{field} {operator} “{value}”", { field, operator: operatorLabel(c.op), value: c.value });
    })
    .join(sep);
}

/**
 * Folder rules: sort incoming inbox mail into folders automatically, in
 * priority order per account (first matching rule wins).
 */
export function RulesEditor({ accounts }: { accounts: AccountMail[] }) {
  const prefs = usePrefs();
  const [accountId, setAccountId] = useState<string>(accounts[0]?.account.id ?? "");
  const [rules, setRules] = useState<Rule[] | null>(null);
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ text: string; undoId: number | null } | null>(null);

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), 10_000);
    return () => clearTimeout(timer);
  }, [notice]);

  useEffect(() => {
    if (accounts.length === 0) {
      setAccountId("");
    } else if (!accounts.some((entry) => entry.account.id === accountId)) {
      setAccountId(accounts[0].account.id);
    }
  }, [accounts, accountId]);

  const current = useMemo(
    () => accounts.find((entry) => entry.account.id === accountId) ?? null,
    [accounts, accountId],
  );

  const folders = useMemo(
    () =>
      current
        ? sortFolders(current.mailboxes).filter((mailbox) => mailbox.selectable && mailbox.role !== "inbox")
        : [],
    [current],
  );

  const folderById = useMemo(() => new Map(folders.map((folder) => [folder.id, folder])), [folders]);

  const reload = useCallback(() => {
    if (!accountId) {
      setRules([]);
      return;
    }
    listRules(accountId).then(setRules, (failure: unknown) => setError(serviceError(String(failure))));
  }, [accountId]);

  useEffect(() => {
    setAdding(false);
    setEditing(null);
    setNotice(null);
    setError(null);
    reload();
  }, [reload]);

  if (accounts.length === 0) {
    return <p className="muted small">{t("Add an account first to set up folder rules.")}</p>;
  }

  const runOnInbox = async (ruleId?: number) => {
    if (!accountId) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const result: RuleRunResult = await runRules(accountId, ruleId ?? null);
      if (result.moved === 0) {
        setNotice({ text: t("No messages in the inbox matched."), undoId: null });
      } else {
        const text = result.undo
          ? fromService(result.undo.description)
          : tn(result.moved, "Moved 1 message.", "Moved {count} messages.");
        setNotice({ text, undoId: result.undo?.id ?? null });
      }
    } catch (failure) {
      setError(serviceError(String(failure)));
    } finally {
      setBusy(false);
    }
  };

  const undoRun = async (id: number) => {
    setBusy(true);
    setError(null);
    try {
      await applyUndo(id);
      setNotice({ text: t("Undone."), undoId: null });
    } catch (failure) {
      setError(serviceError(String(failure)));
    } finally {
      setBusy(false);
    }
  };

  const toggleRule = async (rule: Rule, enabled: boolean) => {
    // Its folder is gone: choose another first.
    if (rule.target_mailbox_id === null || !folderById.has(rule.target_mailbox_id)) {
      setAdding(false);
      setEditing(rule.id);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await saveRule({
        id: rule.id,
        accountId: rule.account_id,
        name: rule.name,
        enabled,
        matchMode: rule.match_mode,
        conditions: rule.conditions,
        targetMailboxId: rule.target_mailbox_id,
        markRead: rule.mark_read,
      });
      reload();
    } catch (failure) {
      setError(serviceError(String(failure)));
    } finally {
      setBusy(false);
    }
  };

  const moveOrder = async (index: number, delta: -1 | 1) => {
    if (!rules || !accountId) return;
    const target = index + delta;
    if (target < 0 || target >= rules.length) return;
    const next = [...rules];
    const [moved] = next.splice(index, 1);
    next.splice(target, 0, moved);
    setRules(next);
    setError(null);
    try {
      await reorderRules(
        accountId,
        next.map((rule) => rule.id),
      );
      reload();
    } catch (failure) {
      setError(serviceError(String(failure)));
      reload();
    }
  };

  const deleteRule = async (id: number) => {
    setBusy(true);
    setError(null);
    try {
      await removeRule(id);
      if (editing === id) setEditing(null);
      reload();
    } catch (failure) {
      setError(serviceError(String(failure)));
    } finally {
      setBusy(false);
    }
  };

  const enabledCount = (rules ?? []).filter((rule) => rule.enabled).length;

  return (
    <div className="account-form">
      {accounts.length > 1 && (
        <Option icon="mail" label={t("Account")}>
          <Select
            label={t("Account")}
            value={accountId}
            options={accounts.map((entry) => ({ id: entry.account.id, label: accountLabel(prefs, entry.account) }))}
            onChange={setAccountId}
          />
        </Option>
      )}
      {error && (
        <p className="error small" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <div className="dock rules-dock">
          <div className="toast" role="status">
            <Icon name="check" size={18} />
            <span>{notice.text}</span>
            {notice.undoId !== null ? (
              <button type="button" disabled={busy} onClick={() => void undoRun(notice.undoId!)}>
                {t("Undo")}
              </button>
            ) : (
              <button type="button" onClick={() => setNotice(null)}>
                {t("Done")}
              </button>
            )}
          </div>
        </div>
      )}
      {folders.length === 0 ? (
        <p className="muted small">
          {t("This account has no other folders yet. Create a folder in the sidebar first.")}
        </p>
      ) : (
        <>
          <div className="rules-bar">
            {!adding && (
              <button
                type="button"
                className="btn small"
                disabled={busy}
                onClick={() => {
                  setEditing(null);
                  setAdding(true);
                }}
              >
                <Icon name="plus" size={15} />
                {t("New rule")}
              </button>
            )}
            {enabledCount > 0 && (
              <button
                type="button"
                className="btn small"
                disabled={busy}
                onClick={() => void runOnInbox()}
              >
                <Icon name="move" size={15} />
                {t("Run rules on inbox")}
              </button>
            )}
          </div>
          {rules === null ? (
            <p className="muted small">{t("Loading…")}</p>
          ) : rules.length === 0 && !adding ? (
            <p className="muted small">
              {t("No rules yet. Rules move matching mail out of the inbox into a folder as it arrives.")}
            </p>
          ) : (
            <ul className="rule-list">
              {rules.map((rule, index) => {
                if (editing === rule.id) {
                  return (
                    <li key={rule.id}>
                      <RuleForm
                        accountId={accountId}
                        folders={folders}
                        rule={rule}
                        onDone={() => {
                          setEditing(null);
                          reload();
                        }}
                        onCancel={() => setEditing(null)}
                        onRemove={() => void deleteRule(rule.id)}
                        onError={setError}
                      />
                    </li>
                  );
                }
                const target = rule.target_mailbox_id === null ? undefined : folderById.get(rule.target_mailbox_id);
                return (
                  <li key={rule.id} className={rule.enabled ? "rule-card" : "rule-card disabled"}>
                    <div className="rule-card-head">
                      <div className="rule-card-title">
                        <strong>{rule.name}</strong>
                        <span className="rule-summary muted small">
                          {target
                            ? t("{conditions} → {folder}", { conditions: summarizeConditions(rule), folder: folderLabel(target) })
                            : summarizeConditions(rule)}
                          {target && rule.mark_read ? ` · ${t("Mark as read")}` : ""}
                        </span>
                        {!target && <span className="rule-gone small">{t("Its folder is gone: choose another.")}</span>}
                      </div>
                      <div className="rule-card-actions">
                        {rules.length > 1 && (
                          <>
                            <button
                              type="button"
                              className="icon-btn"
                              disabled={busy || index === 0}
                              aria-label={t("Move rule up")}
                              title={t("Higher priority")}
                              onClick={() => void moveOrder(index, -1)}
                            >
                              <Icon name="chevronUp" size={14} />
                            </button>
                            <button
                              type="button"
                              className="icon-btn"
                              disabled={busy || index === rules.length - 1}
                              aria-label={t("Move rule down")}
                              title={t("Lower priority")}
                              onClick={() => void moveOrder(index, 1)}
                            >
                              <Icon name="chevronDown" size={14} />
                            </button>
                          </>
                        )}
                        <Toggle
                          on={rule.enabled}
                          onChange={(on) => void toggleRule(rule, on)}
                          label={t("Enable {name}", { name: rule.name })}
                        />
                        <button
                          type="button"
                          className="btn small"
                          disabled={busy}
                          onClick={() => void runOnInbox(rule.id)}
                        >
                          {t("Run")}
                        </button>
                        <button
                          type="button"
                          className="btn small"
                          disabled={busy}
                          onClick={() => {
                            setAdding(false);
                            setEditing(rule.id);
                          }}
                        >
                          {t("Edit")}
                        </button>
                      </div>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
          {adding && (
            <RuleForm
              accountId={accountId}
              folders={folders}
              rule={null}
              onDone={() => {
                setAdding(false);
                reload();
              }}
              onCancel={() => setAdding(false)}
              onError={setError}
            />
          )}
        </>
      )}
    </div>
  );
}

function RuleForm({
  accountId,
  folders,
  rule,
  onDone,
  onCancel,
  onRemove,
  onError,
}: {
  accountId: string;
  folders: MailboxSummary[];
  rule: Rule | null;
  onDone: () => void;
  onCancel: () => void;
  onRemove?: () => void;
  onError: (error: string | null) => void;
}) {
  const [name, setName] = useState(rule?.name ?? "");
  const [matchMode, setMatchMode] = useState<RuleMatchMode>(rule?.match_mode ?? "all");
  const [conditions, setConditions] = useState<RuleCondition[]>(
    rule?.conditions.length ? rule.conditions : [{ field: "from", op: "contains", value: "" }],
  );
  // A rule whose folder is gone waits for a choice; a new one starts on the first folder.
  const [targetId, setTargetId] = useState<number>(
    rule ? (folders.find((f) => f.id === rule.target_mailbox_id)?.id ?? 0) : (folders[0]?.id ?? 0),
  );
  const [markRead, setMarkRead] = useState(rule?.mark_read ?? false);
  const [busy, setBusy] = useState(false);

  const folderOptions = useMemo(
    () => folders.map((folder) => ({ id: folder.id, label: folderLabel(folder) })),
    [folders],
  );

  const updateCondition = (index: number, patch: Partial<RuleCondition>) => {
    setConditions((list) => list.map((item, at) => (at === index ? { ...item, ...patch } : item)));
  };

  const valid =
    name.trim().length > 0 &&
    targetId > 0 &&
    conditions.length > 0 &&
    conditions.every((condition) => condition.value.trim().length > 0);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!valid) return;
    setBusy(true);
    onError(null);
    try {
      await saveRule({
        id: rule?.id ?? null,
        accountId,
        name: name.trim(),
        enabled: rule?.enabled ?? true,
        matchMode,
        conditions: conditions.map((c) => ({ field: c.field, op: c.op, value: c.value.trim() })),
        targetMailboxId: targetId,
        markRead,
      });
      onDone();
    } catch (failure) {
      onError(serviceError(String(failure)));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="template-form rule-form" onSubmit={(event) => void submit(event)}>
      <fieldset>
        <legend>{rule ? rule.name : t("A new rule")}</legend>
        <label className="grow">
          {t("Rule name")}
          <input
            className="input"
            required
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder={t("Enter a rule name")}
          />
        </label>
        <div className="rule-match-row">
          <span className="small muted">{t("Match")}</span>
          <Choice
            label={t("Match mode")}
            value={matchMode}
            options={[
              { id: "all", label: t("All conditions") },
              { id: "any", label: t("Any condition") },
            ]}
            onChange={setMatchMode}
          />
        </div>
        <div className="rule-conditions">
          {conditions.map((condition, index) => (
            <div key={index} className="rule-condition-row">
              <Select
                label={t("Field")}
                className="btn small"
                value={condition.field}
                options={FIELDS}
                onChange={(field) => updateCondition(index, { field })}
              />
              <Select
                label={t("Condition")}
                className="btn small"
                value={condition.op}
                options={OPERATORS}
                onChange={(op) => updateCondition(index, { op })}
              />
              <input
                className="input"
                required
                aria-label={t("Match text")}
                value={condition.value}
                onChange={(event) => updateCondition(index, { value: event.target.value })}
                placeholder={
                  condition.field === "subject" ? t("Enter subject text") : t("Name, address, or @domain")
                }
              />
              {conditions.length > 1 && (
                <button
                  type="button"
                  className="icon-btn"
                  aria-label={t("Remove condition")}
                  onClick={() => setConditions((list) => list.filter((_, at) => at !== index))}
                >
                  <Icon name="close" size={14} />
                </button>
              )}
            </div>
          ))}
          {conditions.length < 20 && (
            <div>
              <button
                type="button"
                className="btn small"
                onClick={() => setConditions((list) => [...list, { field: "subject", op: "contains", value: "" }])}
              >
                <Icon name="plus" size={14} />
                {t("Add condition")}
              </button>
            </div>
          )}
        </div>
        <div className="rule-action-row">
          <label className="rule-folder-label">
            <span className="small muted">{t("Move to folder")}</span>
            <Select
              label={t("Move to folder")}
              value={targetId}
              options={folderOptions}
              onChange={setTargetId}
              placeholder={t("Choose a folder")}
            />
          </label>
          <div className="rule-mark-read">
            <span className="small">{t("Also mark as read")}</span>
            <Toggle on={markRead} onChange={setMarkRead} label={t("Also mark as read")} />
          </div>
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn small" onClick={onCancel} disabled={busy}>
            {t("Cancel")}
          </button>
          {rule && onRemove && (
            <button type="button" className="btn small danger" onClick={onRemove} disabled={busy}>
              {t("Remove")}
            </button>
          )}
          <button type="submit" className="btn small primary" disabled={busy || !valid}>
            {rule ? t("Save") : t("Add")}
          </button>
        </div>
      </fieldset>
    </form>
  );
}
