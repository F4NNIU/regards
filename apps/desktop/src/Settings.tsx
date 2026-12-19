import { Fragment, useEffect, useRef, useState } from "react";
import { type AccountSummary, removeAccount, syncAccount, updateAccount } from "./accounts";
import { inZone, moved, reorderAccounts } from "./accountOrder";
import { type AccountDragLook, useAccountDrag } from "./useAccountDrag";
import { AccountContacts } from "./AccountContacts";
import { AccountFolders } from "./AccountFolders";
import { AgentActivity } from "./AgentActivity";
import { AgentConnect } from "./AgentConnect";
import { NotesSection, VoiceEditor, VoiceSection } from "./AgentVoice";
import type { Identity } from "./identities";
import { AgentsGate } from "./AgentsGate";
import { AccessRequests, ACCESS_RANK as RANK } from "./AccessRequests";
import { AgentHolds } from "./AgentHolds";
import { leafName } from "./views";
import { AGENT_ACCESS_LEVELS, AGENT_SEND_WINDOW, type AgentAccess, setAgentAccess, setAgentSend } from "./agents";
import { AccountLogin } from "./AccountLogin";
import { AddAccount } from "./AddAccount";
import { IdentitiesEditor } from "./IdentitiesEditor";
import { RoutesEditor } from "./RoutesEditor";
import { AssistantPage } from "./AssistantSettings";
import { OauthWaiting, PROVIDERS, useOauth } from "./OauthSignIn";
import { Avatar } from "./Avatar";
import type { ConfirmRequest } from "./Confirm";
import { Icon, type IconName } from "./icons";
import { Menu, type MenuRequest, anchorOf } from "./Menu";
import type { Layout } from "./layout";
import { type Screening, setScreening } from "./smart";
import { RulesEditor } from "./RulesEditor";
import { TemplatesEditor } from "./TemplatesEditor";
import type { AccountMail, MailState, ServiceCheck } from "./mail";
import { KEYED_ACTIONS, keysFor } from "./actions";
import { COMMANDS, MOD_KEY, commandHint, commandKeys, keyText, pressedNames, refusedKey, shortcutList, useShortcuts } from "./shortcuts";
import { ACCOUNT_COLOURS, COLOUR_NAMES, type KeySet, type Prefs, accountColour, accountLabel, setPrefs, usePrefs } from "./prefs";
import { Choice, LinkRow, Option, Select, Toggle } from "./SettingsControls";
import {
  AccessibilityPage,
  AppearancePage,
  BlockedSendersPage,
  ComposerPage,
  EmailGroupsPage,
  GeneralPage,
  NotificationsPage,
  PriorityRows,
  SchedulingPage,
  SupportPage,
} from "./SettingsPages";
import { SignaturesPage } from "./SignaturesPage";
import { useDialogFocus } from "./dialogFocus";
import { appLocale, t, tn } from "./i18n";
import { serviceError } from "./i18n-daemon";
import { composing } from "./ime";

export type SettingsTab =
  | "accounts"
  | "agents"
  | "assistant"
  | "general"
  | "appearance"
  | "notifications"
  | "scheduling"
  | "inbox"
  | "rules"
  | "composer"
  | "signatures"
  | "templates"
  | "accessibility"
  | "shortcuts"
  | "support";

/** Grouped as in the nav; each item has its own colour. Accounts is the person's card above them. */
const GROUPS: { id: SettingsTab; label: string; icon: IconName }[][] = [
  [
    { id: "agents", label: t("Agents"), icon: "agent" },
    { id: "assistant", label: t("Assistant"), icon: "bolt" },
  ],
  [
    { id: "general", label: t("General"), icon: "settings" },
    { id: "appearance", label: t("Appearance"), icon: "sun" },
    { id: "notifications", label: t("Notifications"), icon: "bell" },
    { id: "scheduling", label: t("Scheduling"), icon: "clock" },
  ],
  [
    { id: "inbox", label: t("Inbox"), icon: "inbox" },
    { id: "rules", label: t("Rules"), icon: "filter" },
    { id: "composer", label: t("Composer"), icon: "compose" },
    { id: "signatures", label: t("Signatures"), icon: "signature" },
    { id: "templates", label: t("Templates"), icon: "text" },
  ],
  [
    { id: "accessibility", label: t("Accessibility"), icon: "user" },
    { id: "shortcuts", label: t("Shortcuts"), icon: "keyboard" },
  ],
  [{ id: "support", label: t("Support"), icon: "help" }],
];

export function Settings({
  tab,
  onTab,
  mail,
  service,
  onRecheck,
  layout,
  onLayout,
  screening,
  onScreening,
  confirm,
  focusHold = null,
  newSignature = false,
  onClose,
}: {
  tab: SettingsTab;
  onTab: (tab: SettingsTab) => void;
  mail: MailState;
  service: ServiceCheck;
  onRecheck: () => void;
  layout: Layout;
  onLayout: (change: Partial<Layout>) => void;
  screening: Screening;
  onScreening: (mode: Screening) => void;
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  /** A hold a link asked to see (Agents). */
  focusHold?: number | null;
  /** Signatures opens on a new one (asked from the composer). */
  newSignature?: boolean;
  onClose: () => void;
}) {
  useShortcuts({ Escape: onClose }, { modal: true });
  const sheet = useRef<HTMLElement>(null);
  useDialogFocus(sheet);
  const me = mail.state === "ready" ? mail.accounts[0]?.account : undefined;
  const accounts = mail.state === "ready" ? mail.accounts.map((entry) => entry.account) : [];
  return (
    <div className="backdrop sheet" onMouseDown={onClose}>
      <section
        ref={sheet}
        className="dialog settings"
        role="dialog"
        aria-modal="true"
        aria-label={t("Settings")}
        tabIndex={-1}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <nav className="settings-nav" aria-label={t("Settings")}>
          {/* The person, on a card at the top: their accounts page. */}
          <button
            type="button"
            className={tab === "accounts" ? "settings-me active" : "settings-me"}
            aria-current={tab === "accounts" ? "page" : undefined}
            onClick={() => onTab("accounts")}
          >
            {me ? <Avatar person={{ name: me.display_name, address: me.email }} size="md" /> : <Icon name="user" />}
            <span>
              <strong>{me?.display_name || t("Regards")}</strong>
              {me && <span className="muted">{me.email}</span>}
            </span>
          </button>
          {GROUPS.map((group, index) => (
            <div key={index} className="settings-group">
              {group.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  className={entry.id === tab ? "settings-item active" : "settings-item"}
                  aria-current={entry.id === tab ? "page" : undefined}
                  onClick={() => onTab(entry.id)}
                >
                  <span className="settings-icon">
                    <Icon name={entry.icon} size={18} />
                  </span>
                  {entry.label}
                </button>
              ))}
            </div>
          ))}
        </nav>
        <div className="settings-pane">
          <button type="button" className="icon-btn settings-close" aria-label={t("Close")} title={t("Close (Esc)")} onClick={onClose}>
            <Icon name="close" />
          </button>
          {tab === "assistant" && <AssistantPage />}
          {tab === "general" && <GeneralPage accounts={accounts} />}
          {tab === "accounts" && <AccountsTab mail={mail} confirm={confirm} />}
          {tab === "agents" && <AgentsTab mail={mail} confirm={confirm} focusHold={focusHold} />}
          {tab === "inbox" && (
            <InboxTab layout={layout} onLayout={onLayout} screening={screening} onScreening={onScreening} accounts={accounts} />
          )}
          {tab === "rules" && <RulesTab accounts={mail.state === "ready" ? mail.accounts : []} />}
          {tab === "templates" && <TemplatesTab />}
          {tab === "appearance" && <AppearancePage layout={layout} onLayout={onLayout} accounts={accounts} />}
          {tab === "notifications" && <NotificationsPage accounts={accounts} />}
          {tab === "scheduling" && <SchedulingPage />}
          {tab === "composer" && <ComposerPage accounts={accounts} onAccounts={() => onTab("accounts")} />}
          {tab === "signatures" && <SignaturesPage accounts={accounts} confirm={confirm} startNew={newSignature} />}
          {tab === "accessibility" && <AccessibilityPage />}
          {tab === "shortcuts" && <ShortcutsTab confirm={confirm} />}
          {tab === "support" && <SupportPage service={service} onRecheck={onRecheck} accounts={accounts} confirm={confirm} />}
        </div>
      </section>
    </div>
  );
}

/** Where Settings' account cards are dragged among themselves. */
const CARDS = "settings";

export function AccountsTab({ mail, confirm }: { mail: MailState; confirm: (request: ConfirmRequest) => Promise<boolean> }) {
  const [adding, setAdding] = useState(false);
  const accounts = mail.state === "ready" ? mail.accounts : [];
  const ids = accounts.map((entry) => entry.account.id);
  // The card just moved lights up a moment, so the eye finds where it went.
  const [lit, setLit] = useState<string | null>(null);
  const unlit = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(unlit.current), []);
  const [orderError, setOrderError] = useState<string | null>(null);
  const order = (next: string[], id: string) => {
    setOrderError(null);
    setLit(id);
    clearTimeout(unlit.current);
    unlit.current = setTimeout(() => setLit(null), 700);
    reorderAccounts(next).catch((error: unknown) => setOrderError(String(error)));
  };
  const drag = useAccountDrag(order);
  const many = accounts.length > 1;
  return (
    <>
      <h3>{t("Accounts")}</h3>
      {mail.state === "failed" && <p className="error" role="alert">{mail.message}</p>}
      {accounts.length > 0 && (
        <ul className="account-list">
          {accounts.map((entry) => {
            const id = entry.account.id;
            const step = (by: -1 | 1) => {
              const next = moved(ids, id, by);
              return next ? () => order(next, id) : null;
            };
            return (
              <AccountRow
                key={id}
                entry={entry}
                confirm={confirm}
                many={many}
                order={
                  many
                    ? {
                        handle: (label: string, look: AccountDragLook) => drag.handle(CARDS, id, label, look),
                        carried: drag.carried?.id === id,
                        lit: lit === id,
                        up: step(-1),
                        down: step(1),
                      }
                    : null
                }
              />
            );
          })}
        </ul>
      )}
      {orderError && (
        <p className="error" role="alert">
          {orderError}
        </p>
      )}
      {adding ? (
        <AddAccount onDone={() => setAdding(false)} onCancel={() => setAdding(false)} />
      ) : (
        <button type="button" className="btn" onClick={() => setAdding(true)}>
          <Icon name="plus" size={16} />
          {t("Add account")}
        </button>
      )}
    </>
  );
}

/** How long an agent's send may wait in the Outbox before it goes, when it needn't be approved (ADR-0012 §3). */
const SEND_WINDOWS = [10, 30, 60, 120, 300, 600].filter(
  (seconds) => seconds >= AGENT_SEND_WINDOW.min && seconds <= AGENT_SEND_WINDOW.max,
);
const windowLabel = (seconds: number) => (seconds < 60 ? `${seconds} s` : `${seconds / 60} min`);

/** Levels kept for each account but not yet giving agents more (ADR-0012); none since sends wait for approval. */
const COMING: ReadonlySet<AgentAccess> = new Set();

/**
 * What agents (AI assistants and other programs using Regards through its
 * command line) may do with each account. Only this page changes it; an
 * agent that is refused is sent here, by this name.
 */
function AgentsTab({
  mail,
  confirm,
  focusHold,
}: {
  mail: MailState;
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  focusHold: number | null;
}) {
  const accounts = mail.state === "ready" ? mail.accounts : [];
  // What was chosen here, until the accounts are read again.
  const [chosen, setChosen] = useState<Record<string, AgentAccess>>({});
  // An address's voice, open in its own page.
  const [voiceFor, setVoiceFor] = useState<Identity | null>(null);
  const [error, setError] = useState<string | null>(null);
  const levelOf = (account: AccountSummary) => chosen[account.id] ?? account.agent_access ?? "off";
  // At Send: each send asked (null), or sent after this many seconds unless called back.
  const [windows, setWindows] = useState<Record<string, number | null>>({});
  const windowOf = (account: AccountSummary) =>
    account.id in windows ? windows[account.id] : (account.agent_send_window ?? null);

  const chooseWindow = async (account: AccountSummary, seconds: number | null) => {
    const before = windowOf(account);
    if (seconds !== null && before === null) {
      const ok = await confirm({
        title: t("Let agents' sends from {account} go without asking?", { account: account.email }),
        body: t(
          "Each send then waits {time} in the Outbox, and you are told, so you can call it back. After that it goes. At most 20 an hour go this way; more wait for your approval.",
          { time: windowLabel(seconds) },
        ),
        confirm: t("Send after {time}", { time: windowLabel(seconds) }),
      });
      if (!ok) return;
    }
    setWindows((now) => ({ ...now, [account.id]: seconds }));
    setError(null);
    setAgentSend(account.id, seconds).then(
      (stored) => setWindows((now) => ({ ...now, [account.id]: stored })),
      (failure: unknown) => {
        setWindows((now) => ({ ...now, [account.id]: before }));
        setError(String(failure));
      },
    );
  };

  const choose = async (account: AccountSummary, access: AgentAccess) => {
    if (access === "send") {
      const ok = await confirm({
        title: t("Let agents send from {account}?", { account: account.email }),
        body: t("They could then send mail as you from this account. Each send waits for you to approve it, here in Settings › Agents, and nothing goes out until you do."),
        confirm: t("Allow sending"),
      });
      if (!ok) return;
    }
    const before = levelOf(account);
    setChosen((now) => ({ ...now, [account.id]: access }));
    setError(null);
    setAgentAccess(account.id, access).then(
      (stored) => setChosen((now) => ({ ...now, [account.id]: stored })),
      (failure: unknown) => {
        setChosen((now) => ({ ...now, [account.id]: before }));
        setError(String(failure));
      },
    );
  };

  if (voiceFor) return <VoiceEditor identity={voiceFor} onBack={() => setVoiceFor(null)} />;

  return (
    <>
      <h3>{t("Agents")}</h3>
      <p className="muted settings-lead">
        {t("Agents are AI assistants and other programs that work with your mail through Regards' command line. Each account decides what they may do. Only this page can change it: an agent can't give itself more.")}
      </p>
      {error && <p className="error" role="alert">{error}</p>}
      <AgentsGate />
      <AccessRequests
        accounts={accounts.map(({ account }) => ({ id: account.id, email: account.email, agent_access: levelOf(account) }))}
        confirm={confirm}
        onGranted={(ids, level) =>
          setChosen((now) => {
            const next = { ...now };
            for (const { account } of accounts) {
              if (ids.includes(account.id) && RANK[levelOf(account)] < RANK[level]) next[account.id] = level;
            }
            return next;
          })
        }
      />
      <AgentHolds accounts={accounts.map(({ account }) => ({ id: account.id, email: account.email }))} focus={focusHold} />
      {accounts.length === 0 ? (
        <p className="muted">{t("Add an account first.")}</p>
      ) : (
        <ul className="account-list">
          {accounts.map(({ account }) => {
            const level = levelOf(account);
            const info = AGENT_ACCESS_LEVELS.find((entry) => entry.value === level);
            const window = windowOf(account);
            return (
              <li key={account.id} className="account-row agent-row">
                <Avatar person={{ name: account.display_name, address: account.email }} size="md" />
                <span className="account-text">
                  <strong>{account.email}</strong>
                  <span className="muted agent-allows">
                    {info?.allows}
                    {level === "send" &&
                      (window === null
                        ? t(" Each send waits for you here.")
                        : t(" Each send goes after {time} unless you call it back from the Outbox.", { time: windowLabel(window) }))}
                  </span>
                  {level === "send" && (
                    <label className="agent-send">
                      {t("Sends")}
                      <Select
                        className="agent-level"
                        label={t("Sends")}
                        value={window ?? ""}
                        options={[
                          { id: "", label: t("Ask me each time") },
                          ...SEND_WINDOWS.map((seconds) => ({
                            id: seconds,
                            label: t("Send after {time} unless I call it back", { time: windowLabel(seconds) }),
                          })),
                        ]}
                        onChange={(seconds) => void chooseWindow(account, seconds === "" ? null : seconds)}
                      />
                    </label>
                  )}
                </span>
                <Select
                  className="agent-level"
                  label={t("What agents may do with {account}", { account: account.email })}
                  value={level}
                  options={AGENT_ACCESS_LEVELS.map((entry) => ({ id: entry.value, label: entry.label }))}
                  onChange={(next) => void choose(account, next)}
                />
              </li>
            );
          })}
        </ul>
      )}
      <h4 className="agent-heading">{t("The levels")}</h4>
      <dl className="agent-levels">
        {AGENT_ACCESS_LEVELS.map((entry) => (
          <div key={entry.value}>
            <dt>
              {entry.label}
              {COMING.has(entry.value) && <span className="chip coming">{t("Coming")}</span>}
            </dt>
            <dd>{entry.allows}</dd>
          </div>
        ))}
      </dl>
      <p className="muted settings-note">
        {t("Each level allows what the one before it does. What agents change can be undone from the activity below for a day. Whatever level an account has, changes to more than 50 messages at once and deleting for good wait for you at the top of this page, and so does every send, unless an account lets its sends go after a delay.")}
      </p>
      <VoiceSection accounts={accounts.map(({ account }) => account)} onOpen={setVoiceFor} />
      <NotesSection confirm={confirm} />
      {accounts.length > 0 && (
        <AgentActivity
          accounts={accounts.map(({ account }) => ({ id: account.id, email: account.email }))}
          folderName={(mailboxId) => {
            const mailbox = accounts.flatMap((entry) => entry.mailboxes).find((m) => m.id === mailboxId);
            return mailbox ? leafName(mailbox) : null;
          }}
        />
      )}
      <AgentConnect />
      <AgentsButtonOption />
    </>
  );
}

/** Settings › Agents: the sidebar's Agents button, which its menu can hide. */
function AgentsButtonOption() {
  const prefs = usePrefs();
  return (
    <Option
      icon="agent"
      label={t("Show Agents in the sidebar")}
      description={t("A button at the foot of the sidebar, with ready-made requests to hand an agent, and the agents on this computer.")}
    >
      <Toggle label={t("Show Agents in the sidebar")} on={prefs.agentsButton} onChange={(on) => setPrefs({ agentsButton: on })} />
    </Option>
  );
}

/** The account's name: who your mail is from, unless an address has a name of its own. Saved when you leave the field. */
function AccountName({ account }: { account: AccountSummary }) {
  const [name, setName] = useState(account.display_name);
  const [state, setState] = useState<"idle" | "saving" | "saved">("idle");
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setName(account.display_name), [account.display_name]);
  const save = () => {
    const next = name.trim();
    if (next === account.display_name.trim()) return;
    setState("saving");
    setError(null);
    updateAccount(account.id, next).then(
      (saved) => {
        setName(saved.display_name);
        setState("saved");
      },
      (failure: unknown) => {
        setState("idle");
        setError(String(failure));
      },
    );
  };
  return (
    <label className="account-title">
      {t("Your name")}
      <input
        className="input"
        placeholder={account.email}
        value={name}
        onChange={(event) => {
          setName(event.target.value);
          setState("idle");
        }}
        onBlur={save}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !composing(event)) event.currentTarget.blur();
        }}
      />
      <span className="muted small" aria-live="polite">
        {error ??
          (state === "saving"
            ? t("Saving…")
            : state === "saved"
              ? t("Saved.")
              : t("Who your mail is from. An address with a name of its own (Addresses) keeps it. Empty: the address."))}
      </span>
    </label>
  );
}

/** Moving a card among the others: by dragging it, or Move up and Move down in its ⋯ menu. */
interface CardOrder {
  /** Props that make the card the handle it is dragged by. */
  handle: (label: string, look: AccountDragLook) => object;
  /** Being dragged: faint in its place. */
  carried: boolean;
  /** Just moved: lit a moment. */
  lit: boolean;
  /** One place up, or down; null at that end. */
  up: (() => void) | null;
  down: (() => void) | null;
}

function AccountRow({
  entry,
  confirm,
  many,
  order,
}: {
  entry: AccountMail;
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  /** Several accounts: the unified inbox can leave this one out. */
  many: boolean;
  /** With several accounts: how this one moves among them. */
  order: CardOrder | null;
}) {
  const { account, sync } = entry;
  const [syncing, setSyncing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [addresses, setAddresses] = useState(false);
  const [options, setOptions] = useState(false);
  // Addresses, Details and Remove live in the ⋯ menu at the row's end.
  const [menu, setMenu] = useState<MenuRequest | null>(null);
  // "Change password…" from the row: Details open on the password.
  const [password, setPassword] = useState(0);
  const prefs = usePrefs();
  const colour = accountColour(prefs, account.id);
  // A sign-in with Microsoft or Google that expired or was withdrawn: sign in again.
  const oauth = useOauth(() => setError(null));
  const provider = account.sign_in && account.sign_in !== "password" ? account.sign_in : null;

  const syncNow = async () => {
    setSyncing(true);
    setError(null);
    try {
      await syncAccount(account.id);
    } catch (failure) {
      setError(String(failure));
    } finally {
      setSyncing(false);
    }
  };
  const remove = async () => {
    const ok = await confirm({
      title: t("Remove {account}?", { account: account.email }),
      body: t("Its mail, drafts and unsent messages are removed from this computer, and its saved password is deleted. Nothing changes on the server."),
      confirm: t("Remove account"),
      danger: true,
    });
    if (!ok) return;
    try {
      await removeAccount(account.id);
    } catch (failure) {
      setError(String(failure));
    }
  };

  const problem = serviceError(error ?? oauth.error ?? entry.error ?? sync?.last_error);
  // The push connection keeps failing: new mail arrives only when synced, until it works again.
  const pushStopped = !problem && !sync?.push_active && sync?.push_error ? serviceError(sync.push_error) : null;
  const busy = syncing || Boolean(sync?.running);
  // Live: a green dot and one word; the sentence is its tooltip.
  const live = !account.needs_sign_in && !busy && !problem && !pushStopped && Boolean(sync?.push_active);
  const status = account.needs_sign_in
    ? t("Signed out: sign in again to sync and send")
    : busy
      ? t("Syncing…")
      : problem
        ? t("Sync failed: {problem}", { problem })
        : pushStopped
          ? t("Live updates stopped: {problem}. Trying again…", { problem: pushStopped })
          : sync?.push_active
            ? t("Live")
            : sync?.last_success_at
              ? t("Synced at {time}", { time: new Date(sync.last_success_at).toLocaleTimeString(appLocale()) })
              : t("Not synced yet");
  const name = account.display_name || account.email;
  // What opens under the card is part of its place: a card dropped there goes past it all.
  const zone = order ? inZone(CARDS, account.id) : {};

  return (
    <>
    <li
      className={["account-row account-card", order ? "movable" : "", order?.carried ? "carried" : "", order?.lit ? "lit" : ""].join(" ").trim()}
      {...(order ? order.handle(name, "card") : {})}
    >
      {order && <Icon name="grip" size={16} className="account-grip" />}
      <Avatar person={{ name: account.display_name, address: account.email }} size="lg" ring />
      <div className="account-text">
        <strong>{name}</strong>
        <span className="muted">{account.email}</span>
        {provider && <span className="small muted">{t("Signs in with")} {PROVIDERS[provider].label}</span>}
        <span
          className={problem || pushStopped || account.needs_sign_in ? "small error" : live ? "small muted account-live" : "small muted"}
          title={live ? t("Live: new mail arrives as it comes in") : undefined}
        >
          {status}
        </span>
      </div>
      {/* Only what needs you shows as a button; the rest is in the ⋯ menu. */}
      <div className="account-actions">
        {account.needs_sign_in && provider && (
          <button type="button" className="btn small soft" onClick={() => void oauth.start(provider, account.email)} disabled={oauth.flow !== null}>
            {t("Sign in again")}
          </button>
        )}
        {!provider && problem && (
          <button
            type="button"
            className="btn small soft"
            onClick={() => {
              setOptions(true);
              setPassword((now) => now + 1);
            }}
          >
            {t("Change password…")}
          </button>
        )}
        {!account.needs_sign_in && (
          <button
            type="button"
            className={busy ? "icon-btn small spinning" : "icon-btn small"}
            title={t("Sync now")}
            aria-label={t("Sync now")}
            onClick={syncNow}
            disabled={busy}
          >
            <Icon name="refresh" size={16} />
          </button>
        )}
        <button
          type="button"
          className="icon-btn small account-more"
          title={t("More")}
          aria-label={t("More actions for {account}", { account: name })}
          aria-haspopup="menu"
          aria-expanded={menu !== null}
          onClick={(event) =>
            setMenu({
              anchor: anchorOf(event.currentTarget, "end"),
              label: t("More actions for {account}", { account: name }),
              entries: [
                ...(order
                  ? [
                      { label: t("Move up"), icon: "chevronUp" as const, disabled: !order.up, onSelect: () => order.up?.() },
                      { label: t("Move down"), icon: "chevronDown" as const, disabled: !order.down, onSelect: () => order.down?.() },
                      "separator" as const,
                    ]
                  : []),
                { label: addresses ? t("Hide addresses") : t("Addresses"), icon: "people", onSelect: () => setAddresses(!addresses) },
                { label: options ? t("Hide details") : t("Details"), icon: "settings", onSelect: () => setOptions(!options) },
                "separator",
                { label: t("Remove this account…"), icon: "trash", danger: true, onSelect: () => void remove() },
              ],
            })
          }
        >
          <Icon name="more" size={17} />
        </button>
      </div>
      {menu && <Menu request={menu} onClose={() => setMenu(null)} />}
    </li>
    {oauth.flow && (
      <li {...zone}>
        <OauthWaiting flow={oauth.flow} onCancel={oauth.cancel} />
      </li>
    )}
    {addresses && (
      <li {...zone}>
        <IdentitiesEditor accountId={account.id} />
      </li>
    )}
    {options && (
      <li className="account-options" {...zone}>
        <AccountName account={account} />
        {!provider && <AccountLogin key={password} account={account} open={password > 0 ? "password" : null} />}
        <label className="account-title">
          {t("Label in Regards")}
          <input
            className="input"
            placeholder={account.email}
            value={prefs.accountTitles[account.id] ?? ""}
            onChange={(event) => setPrefs({ accountTitles: { ...prefs.accountTitles, [account.id]: event.target.value } })}
          />
          <span className="muted small">{t("Shown in the sidebar and above the list instead of the address. Only on this computer.")}</span>
        </label>
        {prefs.colourCoding ? (
          <div className="account-colour">
            <span>{t("Colour")}</span>
            <span className="swatches" role="radiogroup" aria-label={t("Colour of {account}", { account: account.email })}>
              {ACCOUNT_COLOURS.map((swatch) => (
                <button
                  key={swatch}
                  type="button"
                  role="radio"
                  aria-checked={swatch === colour}
                  aria-label={COLOUR_NAMES[swatch] ?? swatch}
                  title={COLOUR_NAMES[swatch]}
                  className={swatch === colour ? "swatch chosen" : "swatch"}
                  style={{ background: swatch }}
                  onClick={() => setPrefs({ accountColours: { ...prefs.accountColours, [account.id]: swatch } })}
                />
              ))}
            </span>
          </div>
        ) : (
          <p className="muted small">{t("To give each account a colour, turn on colour coding in Appearance.")}</p>
        )}
        {many && (
          <Option
            icon="inbox"
            label={t("In the unified inbox")}
            description={t("Off: this account's mail shows only in its own inbox, under the sidebar's Inbox.")}
          >
            <Toggle
              label={t("In the unified inbox")}
              on={!prefs.hiddenAccounts.includes(account.id)}
              onChange={(on) =>
                setPrefs({
                  hiddenAccounts: on
                    ? prefs.hiddenAccounts.filter((id) => id !== account.id)
                    : [...prefs.hiddenAccounts.filter((id) => id !== account.id), account.id],
                })
              }
            />
          </Option>
        )}
        <AccountFolders account={account} />
        {many && (
          <details className="account-routes">
            <summary>{t("Mail that arrives here")}</summary>
            <RoutesEditor accountId={account.id} />
          </details>
        )}
        <AccountContacts account={account} confirm={confirm} />
      </li>
    )}
    </>
  );
}

/** How the inbox is sorted, and what happens to mail from people it doesn't know yet. */
function InboxTab({
  layout,
  onLayout,
  screening,
  onScreening,
  accounts,
}: {
  layout: Layout;
  onLayout: (change: Partial<Layout>) => void;
  screening: Screening;
  onScreening: (mode: Screening) => void;
  accounts: AccountSummary[];
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const [groups, setGroups] = useState(false);
  const [blocked, setBlocked] = useState(false);
  const prefs = usePrefs();
  if (groups) return <EmailGroupsPage accounts={accounts} onBack={() => setGroups(false)} />;
  if (blocked) return <BlockedSendersPage accounts={accounts} onBack={() => setBlocked(false)} />;
  const screen = (mode: Screening) => {
    const before = screening;
    onScreening(mode);
    setScreening(mode).then(
      () => setProblem(null),
      (error) => {
        onScreening(before);
        setProblem(String(error));
      },
    );
  };
  return (
    <>
      <h3>{t("Inbox")}</h3>
      <Option
        icon="bolt"
        label={t("Inbox view")}
        description={t("By priority puts priority mail first and folds notifications and newsletters into one row each; By category puts unread mail in a card per category, then what you have seen; By date shows everything together, newest first.")}
      >
        <Choice
          label={t("Inbox view")}
          value={layout.inboxView}
          options={[
            { id: "smart", label: t("By priority") },
            { id: "cards", label: t("By category") },
            { id: "date", label: t("By date") },
          ]}
          onChange={(inboxView) => onLayout({ inboxView })}
        />
      </Option>
      {accounts.length > 1 &&
        accounts.map((account) => (
          <Option key={account.id} icon="inbox" label={accountLabel(prefs, account)} description={t("Its own inbox, opened from the sidebar.")}>
            <Select
              label={t("Inbox view of {account}", { account: account.email })}
              value={layout.accountViews[account.id] ?? "shared"}
              options={[
                { id: "shared", label: t("As above") },
                { id: "smart", label: t("By priority") },
                { id: "cards", label: t("By category") },
                { id: "date", label: t("By date") },
              ]}
              onChange={(choice) => {
                const { [account.id]: _left, ...rest } = layout.accountViews;
                onLayout({ accountViews: choice === "shared" ? rest : { ...rest, [account.id]: choice } });
              }}
            />
          </Option>
        ))}
      <Option
        icon="people"
        label={t("New senders")}
        description={t("Mail from someone you haven't written to: with everyone else, in a card at the top to accept or block, or held back until you accept them.")}
      >
        <Choice
          label={t("New senders")}
          value={screening}
          options={[
            { id: "off", label: t("With everyone") },
            { id: "section", label: t("In a card") },
            { id: "hold", label: t("Held back") },
          ]}
          onChange={screen}
        />
      </Option>
      {problem && <p className="error" role="alert">{problem}</p>}
      <PriorityRows />
      <LinkRow
        icon="newspaper"
        label={t("Email groups")}
        detail={t("Where Notifications, Newsletters, Invitations and Pinned sit, and which accounts are in the unified inbox")}
        onOpen={() => setGroups(true)}
      />
      <LinkRow
        icon="thumbDown"
        label={t("Blocked senders")}
        detail={t("Their mail goes to Junk; unblock them here")}
        onOpen={() => setBlocked(true)}
      />
      <p className="muted settings-note">
        {t("Sorting happens on this computer, from the headers and who you have written to. Nothing is sent anywhere. Open a sender from a message to choose where their mail goes, or to see why a message is where it is.")}
      </p>
    </>
  );
}

/** Folder rules: sort incoming inbox mail into folders automatically. */
function RulesTab({ accounts }: { accounts: AccountMail[] }) {
  return (
    <>
      <h3>{t("Rules")}</h3>
      <p className="muted settings-lead">
        {t("Rules sort new inbox mail into folders as it arrives. They run on this computer from top to bottom, and the first that matches wins. Mail they sort doesn't notify you.")}
      </p>
      <RulesEditor accounts={accounts} />
    </>
  );
}

/** Text to start a message with: written here, or kept from the composer. */
function TemplatesTab() {
  const key = commandHint("template");
  return (
    <>
      <h3>{t("Templates")}</h3>
      <p className="muted settings-lead">
        {key
          ? t(
              "Start a message from one with the templates button in the composer, or {key}. The same list also keeps what you have written as a new template.",
              { key },
            )
          : t("Start a message from one with the templates button in the composer. The same list also keeps what you have written as a new template.")}
      </p>
      <div className="template-hint">
        <strong>{t("Filled in when the template is used")}</strong>
        <ul>
          <li>
            <code>{"{{name}}"}</code> <code>{"{{first name}}"}</code> <code>{"{{last name}}"}</code>: {t("the first person it is to")}
          </li>
          <li>
            <code>{"{{my name}}"}</code> <code>{"{{my first name}}"}</code>: {t("you, as the address it is sent from")}
          </li>
          <li>
            <code>[[a blank]]</code>: {t("left for you to fill in; sending asks first if one is still there")}
          </li>
        </ul>
      </div>
      <TemplatesEditor />
    </>
  );
}

/** Every action's and command's keys now, by id, their names and their icons. */
function allKeys(prefs: Prefs): { keys: Record<string, string[]>; labels: Record<string, string>; icons: Record<string, IconName> } {
  const all = [...KEYED_ACTIONS, ...COMMANDS];
  return {
    keys: { ...keysFor(prefs.keySet, prefs.myKeys), ...commandKeys(prefs.keySet, prefs.myKeys) },
    labels: Object.fromEntries(all.map((one) => [one.id, one.label])),
    icons: Object.fromEntries(all.map((one) => [one.id, one.icon])),
  };
}

function SingleKeysOff() {
  return (
    <p className="muted settings-note">
      {t("Single-key shortcuts are off (Settings › Accessibility): only those with {key}, and keys such as Escape and the arrows, act.", { key: MOD_KEY })}
    </p>
  );
}

function FrameNote() {
  return <p className="muted small">{t("After clicking inside a message's text, click outside it for the keys to work again.")}</p>;
}

/** The ? panel: every key now, to read; Settings › Shortcuts changes them. */
export function ShortcutList() {
  const prefs = usePrefs();
  const { keys, labels } = allKeys(prefs);
  return (
    <>
      <h3>{t("Keyboard shortcuts")}</h3>
      {!prefs.singleKeys && <SingleKeysOff />}
      <dl className="shortcut-list">
        {shortcutList(prefs.keySet, keys, labels).map((shortcut) => (
          <div key={shortcut.action}>
            <dt>
              {shortcut.keys.map((key) => (
                <kbd key={key}>{key}</kbd>
              ))}
            </dt>
            <dd>{shortcut.action}</dd>
          </div>
        ))}
      </dl>
      <FrameNote />
      <p className="muted small">{t("To change them: Settings › Shortcuts.")}</p>
    </>
  );
}

/** What can be chosen as the keys in use: Regards' own, or those of a mail app the person knows. */
const KEY_SETS: { id: KeySet; name: string; about: string }[] = [
  { id: "standard", name: "Regards", about: t("E done, S snooze, R reply all, Shift+R reply.") },
  { id: "classic", name: t("Regards Classic"), about: t("The keys of earlier Regards versions.") },
  { id: "apple", name: "Apple Mail", about: t("Apple Mail's keys, with {key} for Command. What it has no key for keeps its Regards key.", { key: MOD_KEY }) },
  { id: "gmail", name: "Gmail", about: t("Gmail's keys, one at a time: two-key moves such as G then I are not here.") },
  { id: "superhuman", name: "Superhuman", about: t("Superhuman's keys. Enter opens a message here, so A is reply all.") },
];

/** Settings › Shortcuts: which keys are in use, then each thing a key does with its key, changed by pressing another. */
export function ShortcutsTab({ confirm }: { confirm: (request: ConfirmRequest) => Promise<boolean> }) {
  const prefs = usePrefs();
  const [menu, setMenu] = useState<MenuRequest | null>(null);
  const [filter, setFilter] = useState("");
  const current = KEY_SETS.find((set) => set.id === prefs.keySet) ?? KEY_SETS[0];
  const changed = Object.keys(prefs.myKeys).length;
  // The person's own keys were chosen around the set in use: another set starts clean.
  const choose = async (set: (typeof KEY_SETS)[number]) => {
    if (set.id === prefs.keySet) return;
    const ok =
      changed === 0 ||
      (await confirm({
        title: t("Switch to {set}?", { set: set.name }),
        body: tn(changed, "The key you changed goes back to this set's.", "The {count} keys you changed go back to this set's."),
        confirm: t("Switch"),
      }));
    if (ok) setPrefs({ keySet: set.id, myKeys: {} });
  };
  return (
    <>
      <h3>{t("Keyboard shortcuts")}</h3>
      <input
        className="input key-search"
        type="search"
        placeholder={t("Search for an action or a key")}
        aria-label={t("Search for an action or a key")}
        value={filter}
        onChange={(event) => setFilter(event.target.value)}
      />
      <div className="key-set">
        <Icon name="keyboard" size={18} />
        <strong>{t("Keys in use")}</strong>
        <button
          type="button"
          className="btn key-set-choice"
          aria-haspopup="menu"
          aria-label={t("Keys in use: {set}", { set: current.name })}
          onClick={(event) =>
            setMenu({
              anchor: anchorOf(event.currentTarget, "end"),
              label: t("Keys in use"),
              entries: KEY_SETS.map((set) => ({
                label: set.name,
                icon: set === current ? ("check" as const) : ("blank" as const),
                onSelect: () => void choose(set),
              })),
            })
          }
        >
          {current.name}
          <Icon name="upDown" size={14} />
        </button>
      </div>
      <p className="muted small key-set-about">{current.about}</p>
      {changed > 0 && (
        <button type="button" className="btn small key-set-reset" onClick={() => setPrefs({ myKeys: {} })}>
          {t("Back to the key set's keys")}
        </button>
      )}
      {!prefs.singleKeys && <SingleKeysOff />}
      <KeyRows filter={filter} />
      <p className="muted small">{t("Esc, Enter, Tab, the arrows and {key}+C, X and V always do the same thing.", { key: MOD_KEY })}</p>
      <FrameNote />
      {menu && <Menu request={menu} onClose={() => setMenu(null)} />}
    </>
  );
}

/** Keys that only ever modify another. */
const MODIFIERS = ["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock", "OS"];
/** Read and unread are one toggle's halves: they may share a key. */
const halves = (one: string, other: string) => (one === "read" && other === "unread") || (one === "unread" && other === "read");

/** Settings › Shortcuts, by part: what acts on messages first, from one message to the next. */
export const KEY_PARTS: { title: string; ids: string[] }[] = [
  {
    title: t("Message actions"),
    ids: [
      "next",
      "previous",
      "print",
      "reply",
      "replyAll",
      "forward",
      "read",
      "unread",
      "delete",
      "junk",
      "archive",
      "flag",
      "pin",
      "aside",
      "snooze",
      "remind",
      "label",
      "move",
      "copy",
      "again",
      "openAll",
      "foldOlder",
      "mute",
      "priority",
      "unsubscribe",
      "select",
      "selectAll",
      "preview",
      "undo",
    ],
  },
  { title: t("Moving around"), ids: COMMANDS.filter((one) => one.part === "moving").map((one) => one.id) },
  { title: t("Writing"), ids: COMMANDS.filter((one) => one.part === "writing").map((one) => one.id) },
  { title: t("The app"), ids: COMMANDS.filter((one) => one.part === "app").map((one) => one.id) },
];

/** A key as its field shows it: a letter as printed on the key, and "Ctrl + K" with room to read. */
const fieldKey = (name: string) => {
  const text = keyText(name);
  return (/^\p{Ll}$/u.test(text) ? text.toUpperCase() : text).replace(/(?<=.)\+(?=.)/g, " + ");
};

/** Text to search in: lower case, without accents. */
const plain = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/**
 * Everything a key does, each with its key as keycaps: click them and press
 * the new key. Escape, Enter, Tab, the arrows and Ctrl+C/X/V keep theirs.
 * `filter` keeps the rows whose name or key has it.
 */
function KeyRows({ filter }: { filter: string }) {
  const prefs = usePrefs();
  const [capturing, setCapturing] = useState<string | null>(null);
  // What the last change said, shown under its row.
  const [note, setNote] = useState<{ id: string; text: string } | null>(null);
  const { keys, labels } = allKeys(prefs);
  const wanted = plain(filter.trim());
  const squeezed = wanted.replace(/\s/g, "");
  const matches = (id: string) =>
    wanted === "" || plain(labels[id]).includes(wanted) || keys[id].some((key) => plain(fieldKey(key)).replace(/\s/g, "").includes(squeezed));
  const parts = KEY_PARTS.map((part) => ({ title: part.title, ids: part.ids.filter(matches) })).filter((part) => part.ids.length > 0);
  const choose = (id: string, chosen: string[] | null) => {
    const { [id]: _left, ...rest } = prefs.myKeys;
    setPrefs({ myKeys: chosen === null ? rest : { ...rest, [id]: chosen } });
  };
  const capture = (id: string) => (event: React.KeyboardEvent) => {
    if (MODIFIERS.includes(event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") {
      setCapturing(null);
      return;
    }
    const names = pressedNames(event.nativeEvent);
    if (names.length === 0) {
      setNote({ id, text: t("That combination cannot be a shortcut. Try a key alone, with Shift, or with {key}.", { key: MOD_KEY }) });
      return;
    }
    const refused = refusedKey(id, names);
    if (refused) {
      setNote({ id, text: refused });
      return;
    }
    // A key something else had moves here.
    const next = { ...prefs.myKeys, [id]: [names[0]] };
    const from: string[] = [];
    for (const other of Object.keys(keys)) {
      if (other === id || halves(id, other) || !keys[other].some((key) => names.includes(key))) continue;
      next[other] = keys[other].filter((key) => !names.includes(key));
      from.push(labels[other]);
    }
    setPrefs({ myKeys: next });
    setCapturing(null);
    setNote(
      from.length > 0
        ? { id, text: t("{key} is now {action}, no longer {before}.", { key: fieldKey(names[0]), action: labels[id], before: from.join(", ") }) }
        : null,
    );
  };
  if (parts.length === 0) {
    return (
      <p className="muted settings-note" role="status">
        {t("Nothing matches.")}
      </p>
    );
  }
  return (
    <>
      {parts.map((part) => (
        <section key={part.title}>
          <h4 className="key-part-title">{part.title}</h4>
          <ul className="key-rows">
            {part.ids.map((id) => (
              <li key={id} className={capturing === id ? "key-row capturing" : "key-row"}>
                <span className="key-row-name">
                  {Array.isArray(prefs.myKeys[id]) && <span className="key-changed" aria-hidden="true" />}
                  {labels[id]}
                </span>
                {capturing === id ? (
                  <>
                    <span className="muted small key-capture-hint">{t("{key} cancels", { key: keyText("Escape") })}</span>
                    <button
                      type="button"
                      className="key-field-main capturing"
                      ref={(element) => element?.focus()}
                      onKeyDown={capture(id)}
                      onBlur={() => setCapturing(null)}
                    >
                      {t("Press a key…")}
                    </button>
                  </>
                ) : (
                  <>
                    <button
                      type="button"
                      className="key-field-main"
                      aria-label={t("Change the key of {action}", { action: labels[id] })}
                      title={t("Click, then press the new key")}
                      onClick={() => {
                        setNote(null);
                        setCapturing(id);
                      }}
                    >
                      {keys[id].length === 0 && <span className="muted">{t("No key")}</span>}
                      {keys[id].map((key, index) => (
                        <Fragment key={key}>
                          {index > 0 && <span className="key-or"> {t("or")} </span>}
                          <span className="keycap-group">
                            {fieldKey(key)
                              .split(" + ")
                              .map((cap, at) => (
                                <Fragment key={at}>
                                  {at > 0 && <span className="sr-only"> + </span>}
                                  <kbd>{cap}</kbd>
                                </Fragment>
                              ))}
                          </span>
                        </Fragment>
                      ))}
                    </button>
                    <span className="key-field-tools">
                      {Array.isArray(prefs.myKeys[id]) && (
                        <button
                          type="button"
                          className="key-field-tool kept"
                          aria-label={t("{action}: back to the key set's key", { action: labels[id] })}
                          title={t("Back to the key set's key")}
                          onClick={() => choose(id, null)}
                        >
                          <Icon name="back" size={13} />
                        </button>
                      )}
                      {keys[id].length > 0 && (
                        <button
                          type="button"
                          className="key-field-tool"
                          aria-label={t("No key for {action}", { action: labels[id] })}
                          title={t("No key")}
                          onClick={() => choose(id, [])}
                        >
                          <Icon name="close" size={13} />
                        </button>
                      )}
                    </span>
                  </>
                )}
                {note?.id === id && (
                  <p className="muted small key-row-note" role="status">
                    {note.text}
                  </p>
                )}
              </li>
            ))}
          </ul>
        </section>
      ))}
    </>
  );
}
