import { spoken, t, tc, tn } from "./i18n";

/**
 * The background service writes its texts in English: what an undo takes
 * back ("Archived (3 messages)"), what an agent asks for ("Send “Plans” to
 * Ada and Bob"). These are their usual forms in the app's language; any
 * other text stays as the service wrote it.
 */
export function fromService(text: string): string {
  if (spoken() === "en") return text;
  // "Archived (3 messages)": what was done, then how many.
  const many = /^(.*) \((\d+) messages\)$/.exec(text);
  if (many) return `${done(many[1])} ${t("({count} messages)", { count: Number(many[2]) })}`;
  return done(text);
}

/** The count in "1 message", "12 messages". */
const countOf = (words: string) => (words === "1 message" ? 1 : Number(/^(\d+) messages$/.exec(words)?.[1] ?? Number.NaN));

/** "1 message", "12 messages": the count, in the app's language. */
const messages = (words: string) => {
  const count = countOf(words);
  return Number.isNaN(count) ? words : tn(count, "1 message", "{count} messages");
};

/** "Ada", "Ada and Bob", "Ada, Bob and 3 others". */
const people = (names: string) => {
  const others = /^(.*), (.*) and (\d+) others$/.exec(names);
  if (others) return t("{first}, {second} and {count} others", { first: others[1], second: others[2], count: Number(others[3]) });
  const two = /^(.*) and (.*)$/.exec(names);
  return two ? t("{first} and {second}", { first: two[1], second: two[2] }) : names;
};

/** What an undo takes back, in a word or two: kept as `undo|…` in the tables. */
export const UNDONE = [
  "Archived",
  "Moved to Trash",
  "Pinned",
  "Unpinned",
  "Muted",
  "Unmuted",
  "Set aside",
  "Back in the inbox",
  "Snoozed",
  "Reminder set",
  "Reminder off",
  "Deleted a draft",
  "Made a priority",
  "No longer a priority",
  "Discarded a message that was not sent",
  "Sorted by rules",
];

/** The service's sentence patterns, each with what says it here. */
const PATTERNS: [RegExp, (match: RegExpExecArray) => string][] = [
  [/^Moved to (.+)$/, (m) => t("Moved to {folder}", { folder: m[1] })],
  [/^Applied rule “(.*)”$/, (m) => t("Applied rule “{name}”", { name: m[1] })],
  [/^Marked (1 message|\d+ messages) read$/, (m) => tn(countOf(m[1]), "Marked 1 message read", "Marked {count} messages read")],
  [/^Marked (1 message|\d+ messages) unread$/, (m) => tn(countOf(m[1]), "Marked 1 message unread", "Marked {count} messages unread")],
  [/^Flagged (1 message|\d+ messages)$/, (m) => t("Flagged {messages}", { messages: messages(m[1]) })],
  [/^Unflagged (1 message|\d+ messages)$/, (m) => t("Unflagged {messages}", { messages: messages(m[1]) })],
  [/^Changed the flags of (1 message|\d+ messages)$/, (m) => t("Changed the flags of {messages}", { messages: messages(m[1]) })],
  [/^Labelled (1 message|\d+ messages)$/, (m) => t("Labelled {messages}", { messages: messages(m[1]) })],
  [/^Removed a label from (1 message|\d+ messages)$/, (m) => t("Removed a label from {messages}", { messages: messages(m[1]) })],
  [/^Changed the labels of (1 message|\d+ messages)$/, (m) => t("Changed the labels of {messages}", { messages: messages(m[1]) })],
  [/^Blocked (.+)$/, (m) => t("Blocked {who}", { who: m[1] })],
  [/^Saved a note about (.+)$/, (m) => t("Saved a note about {who}", { who: m[1] })],
  [/^Removed a note about (.+)$/, (m) => t("Removed a note about {who}", { who: m[1] })],
  // What an agent asks for.
  [/^Send “(.*)” to (.+)$/, (m) => t("Send “{subject}” to {people}", { subject: m[1], people: people(m[2]) })],
  [/^Schedule “(.*)” to (.+)$/, (m) => t("Schedule “{subject}” to {people}", { subject: m[1], people: people(m[2]) })],
  [/^Delete (1 message|\d+ messages) for good$/, (m) => t("Delete {messages} for good", { messages: messages(m[1]) })],
  [/^Archive (1 message|\d+ messages)$/, (m) => t("Archive {messages}", { messages: messages(m[1]) })],
  [/^Move (1 message|\d+ messages) to the Trash$/, (m) => t("Move {messages} to the Trash", { messages: messages(m[1]) })],
  [/^Move (1 message|\d+ messages) to another folder$/, (m) => t("Move {messages} to another folder", { messages: messages(m[1]) })],
  [/^Change the labels of (1 message|\d+ messages)$/, (m) => t("Change the labels of {messages}", { messages: messages(m[1]) })],
  [/^Pin or unpin (1 message|\d+ messages)$/, (m) => t("Pin or unpin {messages}", { messages: messages(m[1]) })],
  [/^Set aside or bring back (1 message|\d+ messages)$/, (m) => t("Set aside or bring back {messages}", { messages: messages(m[1]) })],
  [/^Snooze (1 message|\d+ messages)$/, (m) => t("Snooze {messages}", { messages: messages(m[1]) })],
  [/^Set reminders on (1 message|\d+ messages)$/, (m) => t("Set reminders on {messages}", { messages: messages(m[1]) })],
  // A suggested signature (ADR-0021, amended): the addresses as written.
  [/^New signature “(.*)”, the default for (.+)$/, (m) => t("New signature “{name}”, the default for {addresses}", { name: m[1], addresses: m[2] })],
  [/^New signature “(.*)”$/, (m) => t("New signature “{name}”", { name: m[1] })],
  [/^Change your signature “(.*)”, the default for (.+)$/, (m) => t("Change your signature “{name}”, the default for {addresses}", { name: m[1], addresses: m[2] })],
  [/^Change your signature “(.*)”$/, (m) => t("Change your signature “{name}”", { name: m[1] })],
  [/^Delete your signature “(.*)”$/, (m) => t("Delete your signature “{name}”", { name: m[1] })],
  [/^Use “(.*)” for (.+)$/, (m) => t("Use “{name}” for {addresses}", { name: m[1], addresses: m[2] })],
  [/^No signature for (.+)$/, (m) => t("No signature for {addresses}", { addresses: m[1] })],
];

function done(text: string): string {
  if (UNDONE.includes(text)) return tc("undo", text);
  for (const [pattern, say] of PATTERNS) {
    const match = pattern.exec(text);
    if (match) return say(match);
  }
  return text;
}

/**
 * What went wrong, as the service wrote it: "the server refused the user
 * name or password: 535 Authentication failed". Its own words are said in
 * the app's language; what a server or the system said after them stays as
 * they said it.
 */
export function serviceError(text: string): string;
export function serviceError(text: string | null | undefined): string | null;
export function serviceError(text: string | null | undefined): string | null {
  if (text == null) return null;
  return spoken() === "en" ? text : wrong(text);
}

/** The service's errors that are a whole sentence, with nothing after them. */
export const ERRORS_ALONE = [
  "the account no longer exists",
  "the saved password is missing; remove the account and add it again",
  "the saved sign-in is missing; sign in again",
  "the account or the message no longer exists",
  "the server does not allow password sign-in on this connection",
  "this server does not take OAuth sign-in",
  "the user name or password contains characters IMAP cannot send",
  "the server ended the connection",
  "the server closed the connection",
  // Sending.
  "there are no recipients",
  "the server is not accepting mail",
  "the server refused EHLO",
  "the server refused STARTTLS",
  "the server refused sign-in",
  "the server refused the user name",
  "sign-in failed for now",
  "the server refused the sender",
  "the server refused the message",
  "the server did not accept the message",
  "the server does not offer STARTTLS, so the password cannot be sent safely",
  "this server does not take OAuth sign-in (AUTH XOAUTH2)",
  "the server offers no password sign-in (AUTH PLAIN or LOGIN)",
  "an address has non-ASCII characters, which this server cannot take",
  "the server did not confirm the message in time; it may or may not have been sent",
  "the server sent unexpected data when starting encryption",
  // Contacts (ADR-0022).
  "the contacts server refused the user name or password",
  "no contacts server was found for this account: enter its address",
  "the contacts server has no address books",
  "that address is not a contacts (CardDAV) server",
  "the contacts server did not send the cards it listed",
  "the password for the contacts server is missing: enter it again",
  "enter the password of the contacts server",
  "this account has no contacts server",
  "this file holds no contacts",
  // Folder rules.
  "give the rule a name",
  "every condition needs text to match",
  "no such rule",
  "choose a folder that belongs to this account",
  "choose a folder other than the inbox",
  // Files the person chose.
  "give the file's full path",
  "that is not a file",
];

/** What the service was doing when a server did not answer in time. */
export const WAITED_FOR = ["connecting", "starting TLS", "waiting for the server greeting", "sending the message", "contacts server"];

/** The service's errors that name something, or end with what a server or the system said. */
const ERRORS: [RegExp, (match: RegExpExecArray) => string][] = [
  // A server's refusal: what it refused, then its own reply.
  [/^(.+?): the server said (\d{3}) ?(.*)$/s, (m) => t("{problem}: the server said {code} {reply}", { problem: wrong(m[1]), code: m[2], reply: m[3] })],
  [/^the server refused the recipient (.+)$/s, (m) => t("the server refused the recipient {address}", { address: m[1] })],
  [/^the server did not answer in time \((.+)\)$/, (m) => t("the server did not answer in time ({step})", { step: WAITED_FOR.includes(m[1]) ? tc("waited for", m[1]) : m[1] })],
  [/^the system credential store is not available: (.*)$/s, (m) => t("the system credential store is not available: {problem}", { problem: wrong(m[1]) })],
  [/^could not save the result: (.*)$/s, (m) => t("could not save the result: {problem}", { problem: wrong(m[1]) })],
  [/^could not read the message: (.*)$/s, (m) => t("could not read the message: {problem}", { problem: wrong(m[1]) })],
  // Signing in with a provider (Google, Microsoft).
  [/^the sign-in with (.+) has expired or was withdrawn; sign in again$/, (m) => t("the sign-in with {provider} has expired or was withdrawn; sign in again", { provider: m[1] })],
  [/^signing in with (.+) is not available in this version of Regards$/, (m) => t("signing in with {provider} is not available in this version of Regards", { provider: m[1] })],
  [/^could not reach (.+?) to renew the sign-in: (.*)$/s, (m) => t("could not reach {provider} to renew the sign-in: {problem}", { provider: m[1], problem: wrong(m[2]) })],
  [/^(.+?) did not renew the sign-in: (.*)$/s, (m) => t("{provider} did not renew the sign-in: {problem}", { provider: m[1], problem: wrong(m[2]) })],
  // Reaching and reading a server.
  [/^the server refused the user name or password: (.*)$/s, (m) => t("the server refused the user name or password: {problem}", { problem: wrong(m[1]) })],
  [/^the server refused the sign-in: (.*)$/s, (m) => t("the server refused the sign-in: {problem}", { problem: wrong(m[1]) })],
  [/^the server's security certificate was not accepted: (.*)$/s, (m) => t("the server's security certificate was not accepted: {problem}", { problem: wrong(m[1]) })],
  [/^the server offers no encryption Regards can use: (.*)$/s, (m) => t("the server offers no encryption Regards can use: {problem}", { problem: wrong(m[1]) })],
  [/^this does not look like an IMAP server: (.*)$/s, (m) => t("this does not look like an IMAP server: {problem}", { problem: wrong(m[1]) })],
  [/^unexpected server behaviour: (.*)$/s, (m) => t("unexpected server behaviour: {problem}", { problem: wrong(m[1]) })],
  [/^cannot reach (\S+): (.*)$/s, (m) => t("cannot reach {server}: {problem}", { server: m[1], problem: wrong(m[2]) })],
  [/^connection to (\S+) failed: (.*)$/s, (m) => t("connection to {server} failed: {problem}", { server: m[1], problem: wrong(m[2]) })],
  [/^"(.*)" is not a valid server name$/, (m) => t("“{server}” is not a valid server name", { server: m[1] })],
  [/^cannot load the system certificates: (.*)$/s, (m) => t("cannot load the system certificates: {problem}", { problem: wrong(m[1]) })],
  [/^connection lost: (.*)$/s, (m) => t("connection lost: {problem}", { problem: wrong(m[1]) })],
  // Sending.
  [/^the message is larger than the server accepts \((\d+) KB, at most (\d+) KB\)$/, (m) => t("the message is larger than the server accepts ({size} KB, at most {limit} KB)", { size: m[1], limit: m[2] })],
  [
    /^the connection was lost while the server was accepting the message \((.*)\); it may or may not have been sent$/s,
    (m) => t("the connection was lost while the server was accepting the message ({problem}); it may or may not have been sent", { problem: wrong(m[1]) }),
  ],
  [/^the connection was lost: (.*)$/s, (m) => t("the connection was lost: {problem}", { problem: wrong(m[1]) })],
  // Contacts (ADR-0022).
  [/^(.+) offers no contacts server that Regards can use$/, (m) => t("{provider} offers no contacts server that Regards can use", { provider: m[1] })],
  [/^the contacts server answered with an error \((\d+)\)$/, (m) => t("the contacts server answered with an error ({status})", { status: m[1] })],
  [/^a contacts file is limited to (\d+) MB$/, (m) => t("a contacts file is limited to {size} MB", { size: m[1] })],
  // Folders the account lacked.
  [/^there is a folder named “(.+)” already, which cannot be used$/, (m) => t("there is a folder named “{name}” already, which cannot be used", { name: m[1] })],
  // Files the person chose: what the system said stays in its own words.
  [/^cannot open the file: (.*)$/s, (m) => t("cannot open the file: {problem}", { problem: m[1] })],
  [/^cannot read the file: (.*)$/s, (m) => t("cannot read the file: {problem}", { problem: m[1] })],
];

function wrong(text: string): string {
  if (ERRORS_ALONE.includes(text)) return t(text);
  for (const [pattern, say] of ERRORS) {
    const match = pattern.exec(text);
    if (match) return say(match);
  }
  return text;
}
