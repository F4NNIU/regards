import { useCallback, useEffect, useState } from "react";
import {
  AGENT_ACCESS_LEVELS,
  type AccessRequest,
  type AgentAccess,
  declineAccess,
  grantAccess,
  listAccessRequests,
} from "./agents";
import { useChanges } from "./changes";
import type { ConfirmRequest } from "./Confirm";
import { fullDate } from "./format";
import { Icon } from "./icons";
import { Select, Toggle } from "./SettingsControls";
import { t } from "./i18n";

/** The requests for access still waiting, kept current (asking and answering are ordinary changes). */
export function usePendingAccessRequests(): AccessRequest[] {
  const [requests, setRequests] = useState<AccessRequest[]>([]);
  const refresh = useCallback(() => {
    listAccessRequests().then(setRequests, () => setRequests([]));
  }, []);
  useEffect(refresh, [refresh]);
  useChanges(refresh);
  return requests;
}

/** Who asks: the app the agent runs in, as it named itself, or just "an agent". */
export const accessAsker = (request: AccessRequest) =>
  request.app ? t("{app} asks for access", { app: request.app }) : t("An agent asks for access");

/** An account as the card offers it. */
export interface AccessAccount {
  id: string;
  email: string;
  agent_access: AgentAccess;
}

/** The levels in order, to compare them. */
export const ACCESS_RANK: Record<AgentAccess, number> = { off: 0, read: 1, triage: 2, send: 3 };
const RANK = ACCESS_RANK;
const LEVELS = AGENT_ACCESS_LEVELS.filter((entry) => entry.value !== "off");
const levelOf = (value: AgentAccess) => AGENT_ACCESS_LEVELS.find((entry) => entry.value === value);

const until = (at: number) => {
  const hours = Math.round((at - Date.now()) / 3_600_000);
  return hours >= 1 ? t("in {hours} h", { hours }) : t("within the hour");
};

/**
 * Settings › Agents (and the dialog of what agents wait for): agents asking
 * for access (ADR-0012 §2). Each card says who asks, for what level and why,
 * in the agent's words; the person picks the accounts to open and the level,
 * then allows, or declines. Opening raises an account to the level, for
 * every agent; an account already there or above is left as it is.
 */
export function AccessRequests({
  accounts,
  confirm,
  onGranted,
}: {
  accounts: AccessAccount[];
  /** Asked before letting agents send. */
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  /** The accounts just opened, and at what level: the page shows them so. */
  onGranted?: (accountIds: string[], level: AgentAccess) => void;
}) {
  const pending = usePendingAccessRequests();
  // Answered here: said so until the page closes, or dismissed.
  const [decided, setDecided] = useState<{ id: number; asker: string; said: string; granted: boolean }[]>([]);
  const waiting = pending.filter((request) => !decided.some((done) => done.id === request.id));
  if (waiting.length === 0 && decided.length === 0) return null;
  return (
    <section className="agent-holds access-requests" aria-label={t("Asking for access")}>
      <h4>
        {t("Asking for access")}
        {waiting.length > 0 && <span className="smart-card-count">{waiting.length}</span>}
      </h4>
      <ul>
        {waiting.map((request) => (
          <AccessCard
            key={request.id}
            request={request}
            accounts={accounts}
            confirm={confirm}
            onDecided={(said, granted) => {
              setDecided((now) => [{ id: request.id, asker: accessAsker(request), said, granted: granted !== null }, ...now]);
              if (granted) onGranted?.(granted.accounts, granted.level);
            }}
          />
        ))}
        {decided.map((done) => (
          <li key={done.id} className={`hold-card decided ${done.granted ? "approved" : "rejected"}`}>
            <div className="hold-head">
              <Icon name={done.granted ? "check" : "close"} size={16} />
              <span className="hold-what">
                <strong>{done.asker}</strong>
                <span className="muted">{done.said}</span>
              </span>
              <button
                type="button"
                className="icon-btn small"
                title={t("Dismiss")}
                aria-label={t("Dismiss")}
                onClick={() => setDecided((now) => now.filter((one) => one.id !== done.id))}
              >
                <Icon name="close" size={13} />
              </button>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}

function AccessCard({
  request,
  accounts,
  confirm,
  onDecided,
}: {
  request: AccessRequest;
  accounts: AccessAccount[];
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  onDecided: (said: string, granted: { accounts: string[]; level: AgentAccess } | null) => void;
}) {
  const [level, setLevel] = useState<AgentAccess>(request.level);
  // The account it named, when it is one here; or the only account there is.
  const [chosen, setChosen] = useState<string[]>(() =>
    request.account_id ? [request.account_id] : accounts.length === 1 ? [accounts[0].id] : [],
  );
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // An account already at the level, or above, has nothing to open.
  const opens = (account: AccessAccount) => RANK[account.agent_access] < RANK[level];
  const toOpen = accounts.filter((account) => chosen.includes(account.id) && opens(account));
  const emails = toOpen.map((account) => account.email).join(", ");

  const allow = async () => {
    if (level === "send") {
      const ok = await confirm({
        title: t("Let agents send from {accounts}?", { accounts: emails }),
        body: t(
          "They could then send mail as you from these accounts. Each send waits for you to approve it, in Settings › Agents, and nothing goes out until you do.",
        ),
        confirm: t("Allow sending"),
      });
      if (!ok) return;
    }
    const ids = toOpen.map((account) => account.id);
    setBusy(true);
    setProblem(null);
    grantAccess(request.id, ids, level)
      .then(
        () =>
          onDecided(t("{accounts}: open to agents at {level}.", { accounts: emails, level: levelOf(level)?.label ?? level }), {
            accounts: ids,
            level,
          }),
        (failure: unknown) => setProblem(String(failure)),
      )
      .finally(() => setBusy(false));
  };
  const decline = () => {
    setBusy(true);
    setProblem(null);
    declineAccess(request.id)
      .then(
        () => onDecided(t("Declined: no account was opened."), null),
        (failure: unknown) => setProblem(String(failure)),
      )
      .finally(() => setBusy(false));
  };

  return (
    <li className="hold-card access">
      <div className="hold-head">
        <Icon name="agent" size={16} />
        <span className="hold-what">
          <strong>{accessAsker(request)}</strong>
          <span className="muted">
            {t("Asked {when}", { when: fullDate(request.created_at) })} · {t("expires {when}", { when: until(request.expires_at) })}
          </span>
        </span>
      </div>
      {request.reason && (
        <>
          <p className="hold-why muted">{t("Why, in its own words:")}</p>
          <p className="hold-said">{request.reason}</p>
        </>
      )}
      {request.address && !request.account_id && (
        <p className="hold-why muted">{t("It named {address}, which is not one of your accounts.", { address: request.address })}</p>
      )}
      <div className="access-level">
        <span>{t("Level")}</span>
        <Select
          className="agent-level"
          label={t("Level")}
          value={level}
          options={LEVELS.map((entry) => ({ id: entry.value, label: entry.label }))}
          onChange={setLevel}
        />
        <span className="muted">{levelOf(level)?.allows}</span>
      </div>
      {accounts.length === 0 ? (
        <p className="hold-why muted">{t("Add an account first.")}</p>
      ) : (
        <ul className="access-accounts" aria-label={t("Accounts to open to agents")}>
          {accounts.map((account) => (
            <li key={account.id}>
              <span className="access-account">
                {account.email}
                <span className="muted"> · {levelOf(account.agent_access)?.label}</span>
              </span>
              {opens(account) ? (
                <Toggle
                  label={t("Open {account} to agents", { account: account.email })}
                  on={chosen.includes(account.id)}
                  onChange={(on) =>
                    setChosen((now) => (on ? [...now, account.id] : now.filter((id) => id !== account.id)))
                  }
                />
              ) : (
                <span className="muted small">{t("Already open")}</span>
              )}
            </li>
          ))}
        </ul>
      )}
      <p className="hold-why muted">
        {t("Every agent can then use these accounts at this level, until you change it in Settings › Agents.")}
      </p>
      {problem && (
        <p className="error hold-why" role="alert">
          {problem}
        </p>
      )}
      <div className="hold-buttons">
        <button type="button" className="btn small" onClick={decline} disabled={busy}>
          {t("Decline")}
        </button>
        <button type="button" className="btn small primary" onClick={() => void allow()} disabled={busy || toOpen.length === 0}>
          {t("Allow")}
        </button>
      </div>
    </li>
  );
}
