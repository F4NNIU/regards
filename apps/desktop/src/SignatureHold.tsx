import type { Editor } from "@tiptap/core";
import { Suspense, lazy, useEffect, useRef, useState } from "react";
import type { Hold, SignatureSuggestion } from "./agents";
import { type Identity, listIdentities } from "./identities";
import { Icon } from "./icons";
import { stylesForEditor } from "./images";
import { type Signature, SIGNATURE_MAX, editorSignature, listSignatures } from "./signatures";
import { t, tn } from "./i18n";

const RichEditor = lazy(() => import("./RichEditor").then((module) => ({ default: module.RichEditor })));

/** A suggested signature as the person edits it before approving. */
export interface SignatureDraft {
  name: string;
  html: string;
  body: string;
  /** The addresses that start with it. */
  defaults: string[];
  /** Their account, when they share one: an address can be in two. */
  account: string | null;
}

/** A `signature` hold's request; null for any other hold. */
export function heldSignature(hold: Hold): SignatureSuggestion | null {
  if (hold.reason !== "signature") return null;
  const params = hold.params as SignatureSuggestion | null;
  return params && typeof params.action === "string" ? params : null;
}

/**
 * Where a signature's links go and how many pictures it has: what to check
 * before it goes out with every message.
 */
export function signatureReach(html: string): { hosts: string[]; pictures: number } {
  const body = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html").body;
  const hosts = new Set<string>();
  for (const link of body.querySelectorAll("a[href]")) {
    const href = link.getAttribute("href") ?? "";
    if (href.toLowerCase().startsWith("mailto:")) {
      hosts.add(href.slice(7).split("?")[0]);
      continue;
    }
    try {
      hosts.add(new URL(href).hostname);
    } catch {
      // Not a link that goes anywhere.
    }
  }
  return { hosts: [...hosts], pictures: body.querySelectorAll("img").length };
}

/** A signature as it goes out: the composer's own rendering, read only, without its bar. */
function Preview({ html, label, quiet = false }: { html: string; label: string; quiet?: boolean }) {
  return (
    <figure className={quiet ? "hold-signature quiet" : "hold-signature"}>
      <figcaption className="muted small">{label}</figcaption>
      <div className="hold-signature-page">
        <Suspense fallback={<p className="muted small">{t("Opening the editor…")}</p>}>
          <RichEditor key={html} initial={stylesForEditor(html)} onChange={() => {}} onSend={() => {}} disabled autofocus={false} toolbar={false} />
        </Suspense>
      </div>
    </figure>
  );
}

/**
 * A signature an agent suggests (ADR-0021, amended): shown as it would go
 * out, beside the one it changes, with the addresses that would start with
 * it and where its links go. While `draft` is set, the person edits it.
 */
export function SignatureHold({
  accounts,
  suggestion,
  draft,
  onDraft,
  disabled,
}: {
  /** Every account: a signature is shared, so its addresses can be in any of them. */
  accounts: string[];
  suggestion: SignatureSuggestion;
  draft: SignatureDraft | null;
  onDraft: (draft: SignatureDraft) => void;
  disabled: boolean;
}) {
  const [signatures, setSignatures] = useState<Signature[]>([]);
  const [identities, setIdentities] = useState<Identity[]>([]);
  const accountIds = accounts.join(",");
  useEffect(() => {
    listSignatures().then(setSignatures, () => setSignatures([]));
    Promise.all(accountIds.split(",").filter(Boolean).map(listIdentities)).then(
      (lists) => setIdentities(lists.flat()),
      () => setIdentities([]),
    );
  }, [accountIds]);

  const current = suggestion.id ? (signatures.find((signature) => signature.id === suggestion.id) ?? null) : null;
  const named = (id: number | null) => signatures.find((signature) => signature.id === id)?.name ?? null;

  if (draft) return <SignatureHoldEditor draft={draft} identities={identities} onDraft={onDraft} disabled={disabled} />;

  // What it would look like: the suggestion, the one it changes, the one deleted or given.
  const shown =
    suggestion.action === "save" ? (suggestion.html ?? "") : current ? editorSignature(current) : "";
  const reach = signatureReach(shown);
  // The addresses that add the signature changed or deleted, and those it would be given to, with what they add now.
  const using = suggestion.id ? identities.filter((identity) => identity.signature_id === suggestion.id).map((identity) => identity.email) : [];
  const given = (suggestion.default_for ?? []).filter((address) => !using.some((one) => one.toLowerCase() === address.toLowerCase()));
  const instead = (address: string) => {
    const identity = identities.find((one) => one.email.toLowerCase() === address.toLowerCase());
    const name = identity ? named(identity.signature_id) : null;
    return name ? t("in place of “{name}”", { name }) : t("which adds none now");
  };

  return (
    <div className="hold-signatures">
      {suggestion.action === "save" && current ? (
        <div className="hold-signature-pair">
          <Preview html={editorSignature(current)} label={t("Now")} quiet />
          <Preview html={shown} label={t("Suggested")} />
        </div>
      ) : suggestion.action === "default" && suggestion.id == null ? (
        <p className="hold-why muted">{t("No signature: messages from these addresses start without one.")}</p>
      ) : (
        <Preview
          html={shown}
          label={
            suggestion.action === "remove"
              ? t("Deleted")
              : suggestion.action === "default"
                ? (current?.name ?? "")
                : t("Suggested")
          }
        />
      )}
      {(using.length > 0 || given.length > 0) && (
        <ul className="hold-signature-facts">
          {using.map((address) => (
            <li key={address}>
              <Icon name="user" size={13} />
              <span>
                {suggestion.action === "remove"
                  ? t("{address} adds it, and will add none", { address })
                  : t("{address} adds it", { address })}
              </span>
            </li>
          ))}
          {given.map((address) => (
            <li key={address}>
              <Icon name="user" size={13} />
              <span>{t("{address} will add it", { address })}</span>
              <span className="muted">{instead(address)}</span>
            </li>
          ))}
        </ul>
      )}
      {suggestion.action !== "remove" && (reach.hosts.length > 0 || reach.pictures > 0) && (
        <p className="hold-signature-reach muted small">
          <Icon name="link" size={12} /> {reach.hosts.length > 0 && t("Its links go to {places}.", { places: reach.hosts.join(", ") })}{" "}
          {reach.pictures > 0 && tn(reach.pictures, "1 picture, kept inside it.", "{count} pictures, kept inside it.")}
        </p>
      )}
    </div>
  );
}

/** The suggestion as the person changes it: its name, its text, and the addresses that start with it. */
function SignatureHoldEditor({
  draft,
  identities,
  onDraft,
  disabled,
}: {
  draft: SignatureDraft;
  identities: Identity[];
  onDraft: (draft: SignatureDraft) => void;
  disabled: boolean;
}) {
  const editor = useRef<Editor | null>(null);
  const [initial] = useState(() => stylesForEditor(draft.html));
  const latest = useRef(draft);
  latest.current = draft;
  return (
    <div className="hold-signature-edit">
      <label className="signature-field">
        <span>{t("Name")}</span>
        <input className="input" value={draft.name} maxLength={80} onChange={(event) => onDraft({ ...draft, name: event.target.value })} disabled={disabled} />
      </label>
      <div className="signature-field">
        <span>{t("Text")}</span>
        <div className="signature-text">
          <Suspense fallback={<p className="muted small">{t("Opening the editor…")}</p>}>
            <RichEditor
              initial={initial}
              onChange={(html) =>
                onDraft({ ...latest.current, html, body: editor.current?.getText({ blockSeparator: "\n" }).trim() ?? latest.current.body })
              }
              onSend={() => {}}
              onEditor={(ready) => {
                editor.current = ready;
              }}
              disabled={disabled}
              autofocus
            />
          </Suspense>
        </div>
        <span className="signature-count muted small">
          <span className="spacer" />
          {draft.body.length} / {SIGNATURE_MAX}
        </span>
      </div>
      {identities.length > 0 && (
        <div className="signature-field">
          <span>{t("Default for")}</span>
          <div className="signature-defaults">
            {identities.map((identity) => (
              <label key={identity.id} className="signature-default">
                <input
                  type="checkbox"
                  checked={draft.defaults.includes(identity.email)}
                  disabled={disabled}
                  onChange={(event) => {
                    const defaults = event.target.checked
                      ? [...draft.defaults, identity.email]
                      : draft.defaults.filter((address) => address !== identity.email);
                    const ticked = new Set(identities.filter((one) => defaults.includes(one.email)).map((one) => one.account_id));
                    onDraft({ ...draft, defaults, account: ticked.size === 1 ? [...ticked][0] : null });
                  }}
                />
                <span>{identity.email}</span>
              </label>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
