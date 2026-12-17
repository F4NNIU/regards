import type { Editor } from "@tiptap/core";
import { Suspense, lazy, useCallback, useEffect, useRef, useState } from "react";
import type { AccountSummary } from "./accounts";
import type { ConfirmRequest } from "./Confirm";
import { textSignature } from "./compose";
import { type Identity, listIdentities } from "./identities";
import { Icon } from "./icons";
import { fileBase64, stylesForEditor, stylesForMail } from "./images";
import { Avatar } from "./Avatar";
import { accountColour, accountLabel, usePrefs } from "./prefs";
import { Select, SubPageHead } from "./SettingsControls";
import { type Signature, SIGNATURE_MAX, listSignatures, removeSignature, saveSignature, setDefaultSignature } from "./signatures";
import { t, tn } from "./i18n";

const RichEditor = lazy(() => import("./RichEditor").then((module) => ({ default: module.RichEditor })));

/** A signature's picture, at most: the daemon keeps it inside the signature (base64, 256 KB). */
const PICTURE_MAX = 190 * 1024;

/** "No signature" in an address's choice: signature ids start at 1. */
const NONE = 0;
/** "New signature…" in an address's choice: writes one that address then starts with. */
const NEW = -1;

/**
 * Settings › Signatures (ADR-0021), laid out as Spark lists a setting: each
 * account with its addresses and the signature each adds by default, then
 * every signature, each opening its editor. One signature can serve several
 * addresses; a message can switch to another in the composer.
 */
export function SignaturesPage({
  accounts,
  confirm,
  startNew = false,
}: {
  accounts: AccountSummary[];
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  /** Open on a new signature's editor (asked from the composer). */
  startNew?: boolean;
}) {
  const [signatures, setSignatures] = useState<Signature[] | null>(null);
  const [identities, setIdentities] = useState<Identity[]>([]);
  const [editing, setEditing] = useState<Signature | "new" | null>(startNew ? "new" : null);
  /** A new signature asked from an address's choice: that address starts with it. */
  const [newFor, setNewFor] = useState<number | null>(null);
  const prefs = usePrefs();
  const [error, setError] = useState<string | null>(null);
  const accountIds = accounts.map((account) => account.id).join(",");
  const reload = useCallback(() => {
    const failed = (failure: unknown) => setError(String(failure));
    listSignatures().then(setSignatures, failed);
    Promise.all(accountIds.split(",").filter(Boolean).map(listIdentities)).then((lists) => setIdentities(lists.flat()), failed);
  }, [accountIds]);
  useEffect(reload, [reload]);

  if (editing) {
    const signature = editing === "new" ? null : editing;
    return (
      <SignatureEditor
        signature={signature}
        identities={identities}
        defaultFor={signature ? null : newFor}
        confirm={confirm}
        onBack={() => {
          setEditing(null);
          setNewFor(null);
          reload();
        }}
      />
    );
  }

  const choose = (identity: Identity, id: number) => {
    setError(null);
    if (id === NEW) {
      setNewFor(identity.id);
      setEditing("new");
      return;
    }
    setDefaultSignature(identity.id, id === NONE ? null : id).then(reload, (failure: unknown) => setError(String(failure)));
  };
  const options = [
    { id: NONE, label: t("No signature") },
    ...(signatures ?? []).map((signature) => ({ id: signature.id, label: signature.name })),
    { id: NEW, label: t("New signature…") },
  ];
  const byAccount = accounts
    .map((account) => ({ account, addresses: identities.filter((identity) => identity.account_id === account.id) }))
    .filter((group) => group.addresses.length > 0);

  return (
    <>
      <div className="signatures-head">
        <h3>{t("Signatures")}</h3>
        <button type="button" className="btn small" onClick={() => setEditing("new")}>
          <Icon name="plus" size={15} />
          {t("New signature")}
        </button>
      </div>
      <p className="muted settings-lead">
        {t("Added below what you write and above a quote, with its formatting and pictures. In a message, point at it to switch to another.")}
      </p>
      {error && (
        <p className="error small" role="alert">
          {error}
        </p>
      )}
      {byAccount.map(({ account, addresses }) => (
        <section key={account.id} className="sig-section" aria-label={accountLabel(prefs, account)}>
          <h4 className="sig-section-head">
            <Avatar person={{ name: account.display_name, address: account.email }} size="xs" ring colour={accountColour(prefs, account.id)} />
            <span>{accountLabel(prefs, account)}</span>
          </h4>
          {addresses.map((identity) => (
            <div key={identity.id} className="sig-row">
              <span className="sig-row-text">
                <span>{identity.email}</span>
                {identity.name && <span className="muted">{identity.name}</span>}
              </span>
              <Select
                label={t("Default signature for {address}", { address: identity.email })}
                value={identity.signature_id ?? NONE}
                options={options}
                onChange={(id) => choose(identity, id)}
              />
            </div>
          ))}
        </section>
      ))}
      <section className="sig-section" aria-label={t("All signatures")}>
        <h4 className="sig-section-head">
          <Icon name="signature" size={18} />
          <span>{t("All signatures")}</span>
        </h4>
        {signatures?.length === 0 && (
          <button type="button" className="sig-row sig-row-link" onClick={() => setEditing("new")}>
            <span className="sig-row-text">
              <span>{t("Write your first signature")}</span>
              <span className="muted">{t("A formal one and a short one for replies are a good start.")}</span>
            </span>
            <Icon name="chevronRight" size={16} />
          </button>
        )}
        {signatures?.map((signature) => (
          <button key={signature.id} type="button" className="sig-row sig-row-link" onClick={() => setEditing(signature)}>
            <span className="sig-row-text">
              <span>{signature.name}</span>
              <span className="muted">{signature.body.replace(/\s*\n\s*/g, " · ").trim()}</span>
            </span>
            <Icon name="chevronRight" size={16} />
          </button>
        ))}
      </section>
    </>
  );
}

/** One signature's name and text, saved or deleted; a new one when `signature` is null. */
function SignatureEditor({
  signature,
  identities,
  defaultFor = null,
  confirm,
  onBack,
}: {
  signature: Signature | null;
  /** Every address, to choose those that add it by default. */
  identities: Identity[];
  /** A new one asked from this address: it starts ticked. */
  defaultFor?: number | null;
  confirm: (request: ConfirmRequest) => Promise<boolean>;
  onBack: () => void;
}) {
  const usedBy = signature ? identities.filter((identity) => identity.signature_id === signature.id).map((identity) => identity.email) : [];
  const [defaults, setDefaults] = useState<Set<number>>(
    () =>
      new Set(
        identities
          .filter((identity) => (signature ? identity.signature_id === signature.id : identity.id === defaultFor))
          .map((identity) => identity.id),
      ),
  );
  const defaultsChanged = identities.some((identity) => defaults.has(identity.id) !== (signature !== null && identity.signature_id === signature.id));
  const [pasting, setPasting] = useState<string | null>(null);
  const [name, setName] = useState(signature?.name ?? "");
  // Written with formatting and pictures: its text is the editor's, its HTML kept beside it.
  const [initial] = useState(() =>
    signature?.html ? stylesForEditor(signature.html) : textSignature(signature?.body ?? ""),
  );
  const [html, setHtml] = useState(initial);
  const [body, setBody] = useState(signature?.body ?? "");
  const editor = useRef<Editor | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const changed = signature === null || name !== signature.name || html !== initial || defaultsChanged;
  const ready = name.trim() !== "" && body.trim() !== "" && body.length <= SIGNATURE_MAX && changed;
  const written = (now: string) => {
    setHtml(now);
    setBody(editor.current?.getText({ blockSeparator: "\n" }).trim() ?? "");
  };
  // Pictures pasted go in the signature itself, not attached to any message yet.
  const pictures = (files: File[]) => {
    for (const file of files) {
      if (file.size > PICTURE_MAX) {
        setError(t("“{name}” is too large for a signature: pictures there can be {size} KB at most.", { name: file.name, size: Math.round(PICTURE_MAX / 1024) }));
        continue;
      }
      void fileBase64(file).then((data) =>
        editor.current?.chain().focus().insertContent({ type: "image", attrs: { src: `data:${file.type};base64,${data}`, alt: "" } }).run(),
      );
    }
  };

  const run = (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    work().then(onBack, (failure: unknown) => {
      setError(String(failure));
      setBusy(false);
    });
  };
  // Saved, then each address whose choice changed adds it, or no longer does.
  const save = () =>
    run(async () => {
      const saved = await saveSignature({ id: signature?.id ?? null, name: name.trim(), body, html: stylesForMail(html) });
      for (const identity of identities) {
        const was = signature !== null && identity.signature_id === signature.id;
        if (defaults.has(identity.id) !== was) await setDefaultSignature(identity.id, defaults.has(identity.id) ? saved.id : null);
      }
    });
  /** HTML pasted from elsewhere (a signature generator, another app) in place of the text. */
  const usePasted = () => {
    if (pasting?.trim()) editor.current?.chain().focus().setContent(pasting).run();
    setPasting(null);
  };
  const remove = () => {
    if (!signature) return;
    void confirm({
      title: t("Delete “{name}”?", { name: signature.name }),
      body:
        usedBy.length > 0
          ? tn(
              usedBy.length,
              "{addresses} adds it by default, and will add no signature. Messages already written keep theirs.",
              "{addresses} add it by default, and will add no signature. Messages already written keep theirs.",
              { addresses: usedBy.join(", ") },
            )
          : t("No address adds it by default. Messages already written keep theirs."),
      confirm: t("Delete"),
      danger: true,
    }).then((ok) => {
      if (ok) run(() => removeSignature(signature.id));
    });
  };

  return (
    <div className="signature-editor">
      <SubPageHead title={signature ? signature.name : t("New signature")} onBack={onBack} />
      <label className="signature-field">
        <span>{t("Name")}</span>
        <input
          className="input"
          value={name}
          maxLength={80}
          placeholder={t("Formal, Short, In English…")}
          onChange={(event) => setName(event.target.value)}
          autoFocus={signature === null}
        />
        <span className="muted small">{t("For you only: it names the signature in lists.")}</span>
      </label>
      <div className="signature-field">
        <span>{t("Text")}</span>
        <div className="signature-text">
          <Suspense fallback={<p className="muted small">{t("Opening the editor…")}</p>}>
            <RichEditor
              initial={initial}
              onChange={written}
              onSend={() => {
                if (ready && !busy) save();
              }}
              onImages={pictures}
              onEditor={(ready) => {
                editor.current = ready;
              }}
              disabled={busy}
              autofocus={false}
            />
          </Suspense>
        </div>
        <span className="signature-count muted small">
          {t("Bold, colours, links and pictures (pasted) go with it.")}{" "}
          <button type="button" className="link" onClick={() => setPasting(pasting === null ? "" : null)}>
            {t("Paste HTML…")}
          </button>
          <span className="spacer" />
          {body.length} / {SIGNATURE_MAX}
        </span>
        {pasting !== null && (
          <div className="signature-paste">
            <textarea
              className="input"
              rows={4}
              autoFocus
              value={pasting}
              placeholder={t("<p>Paste the HTML of a signature made elsewhere</p>")}
              onChange={(event) => setPasting(event.target.value)}
            />
            <div className="signature-buttons">
              <span className="spacer" />
              <button type="button" className="btn small" onClick={() => setPasting(null)}>
                {t("Cancel")}
              </button>
              <button type="button" className="btn small" onClick={usePasted} disabled={!pasting.trim()}>
                {t("Use it")}
              </button>
            </div>
          </div>
        )}
      </div>
      {identities.length > 0 && (
        <div className="signature-field">
          <span>{t("Default for")}</span>
          <div className="signature-defaults">
            {identities.map((identity) => {
              const other = identity.signature_id !== null && identity.signature_id !== signature?.id;
              return (
                <label key={identity.id} className="signature-default">
                  <input
                    type="checkbox"
                    checked={defaults.has(identity.id)}
                    onChange={(event) =>
                      setDefaults((now) => {
                        const next = new Set(now);
                        if (event.target.checked) next.add(identity.id);
                        else next.delete(identity.id);
                        return next;
                      })
                    }
                  />
                  <span>{identity.email}</span>
                  {other && !defaults.has(identity.id) && <span className="muted small">{t("has another")}</span>}
                </label>
              );
            })}
          </div>
          <span className="muted small">{t("New mail, replies and forwards from these addresses start with it.")}</span>
        </div>
      )}
      {error && (
        <p className="error small" role="alert">
          {error}
        </p>
      )}
      <div className="signature-buttons">
        {signature && (
          <button type="button" className="btn small danger" onClick={remove} disabled={busy}>
            {t("Delete")}
          </button>
        )}
        <span className="spacer" />
        <button type="button" className="btn small" onClick={onBack} disabled={busy}>
          {t("Cancel")}
        </button>
        <button type="button" className="btn small primary" onClick={save} disabled={busy || !ready}>
          {t("Save")}
        </button>
      </div>
    </div>
  );
}
