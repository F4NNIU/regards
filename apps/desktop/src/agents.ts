import { invoke } from "@tauri-apps/api/core";
import { t, tc } from "./i18n";

/**
 * What agents (Claude Code, Codex, Cursor and others, through the
 * `regards` CLI or MCP) may do with an account (ADR-0012). Off until its
 * owner allows them; only the app can change it, never an agent.
 */
export type AgentAccess = "off" | "read" | "triage" | "send";

/** Mirrors `AgentsSettings`: the switch for every agent at once. */
export interface AgentsSettings {
  /**
   * On by default. Off, the CLI and MCP get nothing ("agents are turned off
   * in Regards"), whatever each account allows; the accounts keep their levels.
   */
  enabled: boolean;
  /** Agents connected now. */
  connected: number;
  /** The agent apps connected now, as they name themselves (`claude-code`, say). */
  apps: string[];
}

export const agentsSettings = () => invoke<AgentsSettings>("agents_settings");

/** An agent app the Agents menu knows, and how a request is handed to it. */
export interface AgentApp {
  id: "claude-code" | "claude-app" | "codex" | "cursor" | "lm-studio";
  label: string;
  /** Opened with a request ready (`openInAgent`), or only copied to. */
  opens: boolean;
  /** What it does with a request handed to it. */
  hint: string;
  /** Whether a connected app's own name is this one. */
  is: (name: string) => boolean;
}

export const AGENT_APPS: AgentApp[] = [
  {
    id: "claude-code",
    label: t("Claude Code"),
    opens: true,
    hint: t("Opens in a new terminal with the request ready: press Enter there."),
    is: (name) => /claude/i.test(name) && /code/i.test(name),
  },
  {
    id: "claude-app",
    label: t("Claude"),
    opens: true,
    hint: t("Opens a new chat in the Claude app with the request ready: send it there."),
    is: (name) => /claude/i.test(name) && !/code/i.test(name),
  },
  { id: "codex", label: t("Codex"), opens: false, hint: "", is: (name) => /codex/i.test(name) },
  { id: "cursor", label: t("Cursor"), opens: false, hint: "", is: (name) => /cursor/i.test(name) },
  // Runs models on this computer, and takes MCP servers.
  { id: "lm-studio", label: t("LM Studio"), opens: false, hint: "", is: (name) => /lm[ -]?studio/i.test(name) },
];

/** An agent app found on this computer. */
export interface FoundAgentApp {
  id: AgentApp["id"];
  /** Regards is set up in it: its skill is installed, or `regards` is one of its MCP servers. */
  set_up: boolean;
}

/** The agent apps on this computer, found by their settings folders. */
export const agentAppsFound = () => invoke<FoundAgentApp[]>("agent_apps_found");

/** Whether an agent app is connected now. */
const connectedNow = (app: AgentApp, settings: AgentsSettings | null) =>
  Boolean(settings?.apps?.some((name) => app.is(name)));

/** Whether an agent app is found on this computer, or connected now from elsewhere. */
export const isFound = (app: AgentApp, settings: AgentsSettings | null, found: FoundAgentApp[]) =>
  found.some((entry) => entry.id === app.id) || connectedNow(app, settings);

/** Whether an agent app is connected: Regards is set up in it, or it is connected now. */
export const isConnected = (app: AgentApp, settings: AgentsSettings | null, found: FoundAgentApp[] | null) =>
  Boolean(found?.some((entry) => entry.id === app.id && entry.set_up)) || connectedNow(app, settings);

/** Mirrors `regards path --json`: whether agents can run `regards` from a terminal. */
export interface CommandLine {
  /** `regards` is found on the PATH of new terminals. */
  on_path: boolean;
  /** The folder it is in. */
  folder: string;
  /** Whether `commandLine("add")` can put it there (Windows); elsewhere the person links it. */
  can_add: boolean;
  /** Whether this call changed the Path. */
  changed: boolean;
}

/**
 * Where the `regards` command stands; `add` puts its folder on the user's
 * Path, `remove` takes it off (Windows). Takes a few seconds when it changes
 * something: running apps are told. Terminals opened afterwards find it.
 */
export const commandLine = (change?: "add" | "remove") =>
  invoke<CommandLine>("command_line", { change: change ?? null });

/** Open Cursor, asking it to add Regards as an MCP server: the person confirms there. */
export const addToCursor = () => invoke<void>("add_to_cursor");

/** Open LM Studio, asking it to add Regards as an MCP server: the person confirms there. */
export const addToLmStudio = () => invoke<void>("add_to_lm_studio");

/** Open Claude Code or the Claude app with a request ready to send (nothing is sent until the person does). */
export const openInAgent = (app: "claude-code" | "claude-app", prompt: string) =>
  invoke<void>("open_in_agent", { app, prompt });

/** Off also ends the connections of the agents connected now. */
export const setAgentsEnabled = (enabled: boolean) => invoke<AgentsSettings>("agents_set_enabled", { enabled });

/** End every agent's connection now; they may connect again. Returns how many there were. */
export const disconnectAgents = () => invoke<number>("agents_disconnect");

export interface AgentAccessLevel {
  value: AgentAccess;
  label: string;
  /** What it allows, for a settings page. */
  allows: string;
}

/** The levels, each allowing what the one before it does, and more. */
export const AGENT_ACCESS_LEVELS: AgentAccessLevel[] = [
  { value: "off", label: t("Off"), allows: t("Agents don't see this account.") },
  { value: "read", label: tc("agent level", "Read"), allows: t("List, search and read mail. Reading doesn't mark it read.") },
  {
    value: "triage",
    label: tc("agent level", "Triage"),
    allows: t("Read, and write drafts and organise: archive, move, flag, pin, snooze, senders."),
  },
  { value: "send", label: tc("agent level", "Send"), allows: t("Triage, and send.") },
];

export const setAgentAccess = (accountId: string, access: AgentAccess) =>
  invoke<{ agent_access: AgentAccess }>("account_set_agent_access", { accountId, access }).then(
    (result) => result.agent_access,
  );

/** The undo window an agent's sends may go with, in seconds (ADR-0012 §3). */
export const AGENT_SEND_WINDOW = { min: 10, max: 600 } as const;

/**
 * How an agent's sends go from an account (at Send access): each waits for
 * approval (`null`, the default), or goes after `windowSeconds` (10 to 600),
 * during which the person is told and can call it back from the Outbox.
 * At most 20 an hour go so; more wait for approval.
 */
export const setAgentSend = (accountId: string, windowSeconds: number | null) =>
  invoke<{ agent_send_window: number | null }>("account_set_agent_send", { accountId, windowSeconds }).then(
    (result) => result.agent_send_window,
  );

/** What became of an agent's request. `held`, `approved` and `rejected` come with send approvals. */
export type AgentDecision = "allowed" | "denied" | "held" | "approved" | "rejected";

/** One request an agent made (ADR-0012 §4). */
export interface AgentActivity {
  id: number;
  /** Unix ms. */
  at: number;
  /** The agent's connection: requests made together share it. */
  session: string;
  /** What it came through: "cli" or "mcp". */
  client: string;
  /** The daemon method, such as "message.get" or "search.query". */
  method: string;
  /** Its parameters, secrets taken out; `{ cut: "…" }` when long. */
  args: unknown;
  /** The account it acted on, when it named one, and what that account allowed then. */
  account_id: string | null;
  access: AgentAccess | null;
  decision: AgentDecision;
  /** Set when it failed; `decision` is "denied" when it was not allowed. */
  error_code: number | null;
  error: string | null;
  duration_ms: number;
  /** For a change it made: how what it changed stood before (messages, a draft or a sender). */
  before: unknown;
  /**
   * What reverses that change, for `applyUndo` (accounts.ts), while
   * `undoable`: what an agent did can be undone for a day, and once.
   */
  undo_id: number | null;
  undoable: boolean;
  /** Until when it can be undone (ms since the epoch), while it can. */
  undo_until?: number | null;
  /**
   * Where its undo stands: still `open`, `used` (it was undone) or
   * `expired`; `null` when the change had none. A daemon that does not
   * say leaves `undoable` to go by.
   */
  undo_state?: "open" | "used" | "expired" | null;
}

export interface AgentActivityPage {
  entries: AgentActivity[];
  /** Pass back as `before` for older entries. */
  next: number | null;
}

/**
 * What agents did, newest first: every request, allowed or refused, kept 90
 * days. Recording wakes no client, so refresh while the page is open.
 */
export const listAgentActivity = (
  options: { accountId?: string | null; before?: number | null; limit?: number | null } = {},
) =>
  invoke<AgentActivityPage>("agent_activity", {
    accountId: options.accountId ?? null,
    before: options.before ?? null,
    limit: options.limit ?? null,
  });

/** Why an agent's request waits for the person: `voice` is a suggested voice, `note` a note with a link, an address or bank details (ADR-0020), `signature` a suggested signature (ADR-0021). */
export type HoldReason = "sending" | "bulk" | "delete" | "voice" | "note" | "signature";

/**
 * A `signature` hold's request (signature.suggest): a signature to write
 * or change (`save`, a new one without `id`), to delete (`remove`), or
 * only the addresses that start with one (`default`, `id` null: none).
 * The daemon sanitises `html` when it holds it, as on a save.
 */
export interface SignatureSuggestion {
  action: "save" | "remove" | "default";
  id?: number | null;
  name?: string;
  html?: string;
  body?: string;
  /** Addresses that start new mail, replies and forwards with it from then on. */
  default_for?: string[];
  /** Their account, when an address is in more than one. */
  account_id?: string | null;
}
export type HoldStatus = "pending" | "approved" | "rejected" | "expired" | "failed";

/** What an agent asked that waits (or waited) for the person (ADR-0012 §3). */
export interface Hold {
  id: number;
  /** Unix ms. Undecided by `expires_at` (a day later), it expires. */
  created_at: number;
  expires_at: number;
  session: string;
  client: string;
  account_id: string;
  /** The request as the agent made it: run as is once approved. */
  method: string;
  params: unknown;
  /** For the person: "Send “Plans” to Bob", "Archive 120 messages", "Delete 1 message for good". */
  description: string;
  reason: HoldReason;
  /** For a send: the draft (`getDraft`). Changed since it was held, it is not sent on approval. */
  draft_id: number | null;
  status: HoldStatus;
  decided_at: number | null;
  /** Once approved: what running it gave, or (status "failed") why it could not run. */
  result: unknown;
  error: string | null;
  /**
   * For a send: the same message (recipients, subject, text) was already
   * asked to be sent in this account within the last day. `hold_id` and
   * `status`: the request it waited as and what became of it; both null
   * when it went by itself after the account's undo window.
   */
  repeats?: { asked_at: number; hold_id: number | null; status: HoldStatus | null } | null;
  /** For a change to messages: which, as they were when the agent asked, and the folder they would go to. */
  about?: { messages: HeldMessage[]; to_folder?: string | null } | null;
}

export interface HeldMessage {
  id: number;
  account_id: string;
  folder: string;
  subject: string;
  from: { name: string | null; address: string | null } | null;
  /** Unix ms. */
  received_at: number;
  message_id: string | null;
}

/** Holds, newest first; only those still waiting with `pending`. */
export const listHolds = (pending = true) =>
  invoke<{ holds: Hold[] }>("hold_list", { pending }).then((result) => result.holds);
/** It runs as the agent asked; the hold comes back with its result. */
/**
 * Approve a hold; `text`: a suggested voice (`reason: "voice"`) as the
 * person edited it; `signature`: a suggested signature as edited.
 */
export const approveHold = (id: number, text?: string, signature?: SignatureSuggestion) =>
  invoke<Hold>("hold_approve", { id, ...(text === undefined ? {} : { text }), ...(signature === undefined ? {} : { signature }) });
export const rejectHold = (id: number) => invoke<Hold>("hold_reject", { id });

/** Mirrors `AccessRequestStatus`. */
export type AccessRequestStatus = "pending" | "granted" | "declined" | "expired";

/**
 * Mirrors `AccessRequestView`: an agent asks for access (ADR-0012 §2), from
 * `regards request-access`. Every account is closed to agents until its
 * owner opens it; the person answers here.
 */
export interface AccessRequest {
  id: number;
  created_at: number;
  /** Undecided by then, it expires. */
  expires_at: number;
  /** What it came through (`cli`, `mcp`), and the app the agent runs in, as it named itself. */
  client: string;
  app: string | null;
  /** What it asks for: never "off". */
  level: AgentAccess;
  /** The account it named, as written. */
  address: string | null;
  /** The account here that `address` names, if there is one. */
  account_id: string | null;
  /** Why, in the agent's own words. */
  reason: string | null;
  status: AccessRequestStatus;
  decided_at: number | null;
  /** The accounts opened, once granted. */
  granted: string[];
}

/** The requests for access still waiting, oldest first. */
export const listAccessRequests = () =>
  invoke<{ requests: AccessRequest[] }>("access_requests").then((result) => result.requests);
/** Open these accounts to agents at `level`; an account already at it or above keeps its own. */
export const grantAccess = (id: number, accountIds: string[], level: AgentAccess) =>
  invoke<AccessRequest>("access_grant", { id, accountIds, level });
export const declineAccess = (id: number) => invoke<AccessRequest>("access_decline", { id });

/** What an agent's request did, for the activity filter. */
export type ActivityKind = "reading" | "sorting" | "sending";

/**
 * Reading (listing, opening, searching mail and drafts), sorting (moving,
 * marking, snoozing, labelling, choosing where senders go) or sending
 * (writing and sending). Other requests (asking what it asked for, trying
 * to change its access) are none of these.
 */
export function activityKind(method: string): ActivityKind | null {
  if (/^(draft\.(create|reply|forward|again|update|revise|delete|send|attach_file|attach_image|add_file|copy_file|detach)|outbox\.)/.test(method)) return "sending";
  if (/^message\.(archive|trash|delete|move|copy|set_flags|pin|snooze|set_aside|remind|set_labels)$|^sender\./.test(method)) return "sorting";
  if (/^(account|mailbox|message|draft|search|smart|thread|attachment|people)\.(list|get|html|view|explain|overview|query|server|preview|source|suggest)$/.test(method))
    return "reading";
  if (/^(contacts\.(lookup|search)|memory\.get|signature\.list)$/.test(method)) return "reading";
  return null;
}
