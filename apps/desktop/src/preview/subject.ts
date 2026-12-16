// The daemon cleans a reply's and a forward's subject (`reply_subject` and
// `forward_subject` in `regards-core`). The preview says the same, so what it
// shows is what the app sends.

/** What a subject's prefix stands for. */
type Prefix = "reply" | "forward";

/** Words that mean "reply", in the languages the people writing use. */
const REPLY = ["re", "aw", "sv", "antw", "réf", "ref", "回复", "答复", "回覆"];
/** Words that mean "forward". */
const FORWARD = ["fwd", "fw", "wg", "tr", "rv", "转发", "轉寄", "转寄"];
/** Deep enough for a mail loop gone long, shallow enough to stay bounded. */
const MAX_PREFIXES = 32;
/** Spaces a client may write around a prefix's word and colon, the full-width ones too. */
const SPACES = /^[ \t\u3000\u00a0]+/;

/** "Re: subject", without piling up prefixes. */
export function replySubject(subject: string): string {
  const { found, rest } = split(subject);
  // A reply to a forward says so: the forward is part of the conversation.
  return `Re: ${found.includes("forward") ? "Fwd: " : ""}${rest.trimEnd()}`;
}

/** "Fwd: subject", without piling up prefixes. */
export function forwardSubject(subject: string): string {
  const { rest } = split(subject);
  return `Fwd: ${rest.trimEnd()}`;
}

/** The prefixes a subject opens with, and what is left of it. */
function split(subject: string): { found: Prefix[]; rest: string } {
  const found: Prefix[] = [];
  let rest = subject;
  for (let depth = 0; depth < MAX_PREFIXES; depth++) {
    const after = leading(rest);
    if (after === null) return { found, rest };
    found.push(after.prefix);
    rest = after.rest;
  }
  return { found, rest };
}

/** The prefix `text` opens with, if it opens with one, and what follows it. */
function leading(text: string): { prefix: Prefix; rest: string } | null {
  const trimmed = text.replace(SPACES, "");
  for (const [prefix, words] of [
    ["reply", REPLY],
    ["forward", FORWARD],
  ] as const) {
    for (const word of words) {
      const after = stripWord(trimmed, word);
      if (after === null) continue;
      // A word alone is not a prefix: "Réunion: notes" has no prefix in it.
      const rest = colon(after);
      if (rest === null) continue;
      return { prefix, rest: rest.replace(SPACES, "") };
    }
  }
  return null;
}

/** What follows a `:` or `：` ending a prefix word, Outlook's "RE[2]:" count allowed. */
function colon(text: string): string | null {
  const trimmed = text.replace(SPACES, "");
  const count = trimmed.match(/^\[\d+\]/);
  const after = (count ? trimmed.slice(count[0].length) : trimmed).replace(SPACES, "");
  return after.startsWith(":") || after.startsWith("：") ? after.slice(1) : null;
}

/** `text` without its leading `word`, compared letter by letter without case. */
function stripWord(text: string, word: string): string | null {
  const letters = Array.from(text);
  const wanted = Array.from(word);
  if (letters.length < wanted.length) return null;
  for (let index = 0; index < wanted.length; index++) {
    if (letters[index].toLowerCase() !== wanted[index].toLowerCase()) return null;
  }
  return letters.slice(wanted.length).join("");
}
