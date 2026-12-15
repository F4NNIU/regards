import type { CSSProperties } from "react";
import type { Person } from "./accounts";
import { useContactPhoto } from "./contacts";

/** How many avatar colours the stylesheet defines (`.avatar.hue-0` …). */
const HUES = 8;

/** Up to two letters for a person: from the name's first and last words, else the address. */
export function initials(person: Person | null): string {
  const words = (person?.name ?? "")
    .replace(/["'()[\]<>]/g, " ")
    .split(/\s+/)
    .filter((word) => /\p{L}|\p{N}/u.test(word));
  if (words.length > 0) {
    const first = Array.from(words[0])[0] ?? "";
    const last = words.length > 1 ? (Array.from(words[words.length - 1])[0] ?? "") : "";
    return (first + last).toUpperCase();
  }
  const local = (person?.address ?? "").split("@")[0].replace(/[^\p{L}\p{N}]/gu, "");
  return Array.from(local).slice(0, 1).join("").toUpperCase() || "?";
}

/** The same person always gets the same colour. */
export function hue(person: Person | null): number {
  const key = (person?.address ?? person?.name ?? "").toLowerCase();
  let hash = 2166136261;
  for (let index = 0; index < key.length; index++) {
    hash ^= key.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return (hash >>> 0) % HUES;
}

/**
 * A coloured circle with initials, optionally ringed; or the person's photo
 * from the person's own contacts (ADR-0022). Regards fetches no other
 * pictures of people.
 */
export function Avatar({
  person,
  size = "md",
  ring = false,
  colour = null,
}: {
  person: Person | null;
  size?: "xs" | "sm" | "md" | "lg" | "xl";
  ring?: boolean;
  /** An account's colour (colour coding): drawn as the ring. */
  colour?: string | null;
}) {
  const photo = useContactPhoto(person?.address);
  return (
    <span
      className={`avatar ${size} hue-${hue(person)}${ring || colour ? " ring" : ""}${photo ? " photo" : ""}`}
      style={colour ? ({ "--ring": colour } as CSSProperties) : undefined}
      aria-hidden="true"
    >
      {photo ? <img src={photo} alt="" draggable={false} /> : initials(person)}
    </span>
  );
}
