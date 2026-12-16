import { invoke } from "@tauri-apps/api/core";
import type { UndoInfo } from "./accounts";

export type RuleMatchMode = "all" | "any";
export type RuleField = "from" | "to" | "cc" | "subject";
export type RuleOperator = "contains" | "not_contains" | "equals" | "starts_with" | "ends_with";

export interface RuleCondition {
  field: RuleField;
  op: RuleOperator;
  value: string;
}

/** A folder rule that sorts incoming inbox mail on this device. */
export interface Rule {
  id: number;
  account_id: string;
  name: string;
  enabled: boolean;
  match_mode: RuleMatchMode;
  conditions: RuleCondition[];
  /** `null` once its folder is gone (deleted, or renamed in webmail): it sorts nothing until another is chosen. */
  target_mailbox_id: number | null;
  mark_read: boolean;
  position: number;
  updated_at: number;
}

export interface RuleRunResult {
  matched: number;
  moved: number;
  undo: UndoInfo | null;
}

/** Rules of one account (or every account when omitted), in priority order. */
export const listRules = (accountId?: string) =>
  invoke<{ rules: Rule[] }>("rule_list", { accountId: accountId ?? null }).then((result) => result.rules);

/** Add a rule (no `id`) or update one. */
export const saveRule = (rule: {
  id: number | null;
  accountId: string;
  name: string;
  enabled: boolean;
  matchMode: RuleMatchMode;
  conditions: RuleCondition[];
  targetMailboxId: number;
  markRead: boolean;
}) =>
  invoke<Rule>("rule_save", {
    rule: {
      id: rule.id ?? undefined,
      account_id: rule.accountId,
      name: rule.name,
      enabled: rule.enabled,
      match_mode: rule.matchMode,
      conditions: rule.conditions,
      target_mailbox_id: rule.targetMailboxId,
      mark_read: rule.markRead,
    },
  });

/** Put an account's rules in this priority order (first match wins). */
export const reorderRules = (accountId: string, ids: number[]) =>
  invoke("rule_reorder", { accountId, ids });

/** Remove a rule; mail already moved stays where it is. */
export const removeRule = (id: number) => invoke("rule_remove", { id });

/** Run all enabled rules of an account (or one rule) against mail currently in its inbox. */
export const runRules = (accountId: string, ruleId?: number | null) =>
  invoke<RuleRunResult>("rule_run", { accountId, ruleId: ruleId ?? null });
