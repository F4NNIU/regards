import { invoke } from "@tauri-apps/api/core";
import { textSignature } from "./compose";
import type { Identity } from "./identities";
import { stylesForEditor } from "./images";

/**
 * Signatures (ADR-0021): a list for every account, each named for the
 * person; each address uses one as its default, or none. Plain text, or
 * formatted with pictures (`html`), its text then kept beside it.
 */
export interface Signature {
  id: number;
  /** For the person only: "Formal", "Short". */
  name: string;
  /** Its text; with `html`, the formatted version's. */
  body: string;
  /** The formatted version, its pictures embedded (`data:`), colours as styles. */
  html?: string | null;
  updated_at: number;
}

/** A signature as the composer's editor holds it: its formatted version (styles marked), or its text's; nothing for none. */
export const editorSignature = (signature: Signature | null): string =>
  signature?.html ? stylesForEditor(signature.html) : textSignature(signature?.body ?? "");

/**
 * The ways a message's text may hold a signature, as the editor has them: as
 * `editorSignature` puts it in, then, for a formatted one, its text alone, as
 * a draft made with the text only holds it. None for none.
 */
export function signatureForms(signature: Signature | null): string[] {
  if (!signature) return [];
  const [formatted, text] = [editorSignature(signature), textSignature(signature.body)];
  return [...new Set([formatted, text])].filter(Boolean);
}

/** Most characters a signature may have. */
export const SIGNATURE_MAX = 5000;

/** Every signature, by name. */
export const listSignatures = () =>
  invoke<{ signatures: Signature[] }>("signature_list").then((result) => result.signatures);

/** Add one (no `id`) or change one. */
export const saveSignature = (signature: { id: number | null; name: string; body: string; html?: string | null }) =>
  invoke<Signature>("signature_save", { signature: { ...signature, id: signature.id ?? undefined } });

/** Delete one: the addresses that used it have none from then on. */
export const removeSignature = (id: number) => invoke("signature_remove", { id });

/** An address's default signature, or none (`null`). */
export const setDefaultSignature = (identityId: number, signatureId: number | null) =>
  invoke<Identity>("identity_set_signature", { id: identityId, signatureId });

/** The signature a message's text has, among `signatures`: the one whose text it holds, the longest first. */
export function signatureIn(text: string, signatures: Signature[]): Signature | null {
  const found = signatures
    .filter((signature) => signature.body.trim() && text.includes(signature.body.trimEnd()))
    .sort((a, b) => b.body.length - a.body.length);
  return found[0] ?? null;
}

/**
 * The signature before or after the one with `id` in `signatures`, round and
 * round: from none, the first going forward and the last going back; none
 * when there are no signatures.
 */
export function stepSignature(signatures: Signature[], id: number | null, by: 1 | -1): Signature | null {
  const count = signatures.length;
  if (count === 0) return null;
  const at = signatures.findIndex((signature) => signature.id === id);
  return signatures[at < 0 ? (by > 0 ? 0 : count - 1) : (at + by + count) % count];
}
