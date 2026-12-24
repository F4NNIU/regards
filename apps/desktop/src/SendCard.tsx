import { useEffect, useRef, useState } from "react";
import { getMessage } from "./accounts";
import { type Draft, type DraftAttachment, draftHtmlUrl } from "./compose";
import { dayDate, fileKind, fileSize, peopleFull, personName } from "./format";
import { Icon } from "./icons";
import { t, tn } from "./i18n";
import { useDark } from "./theme";

/** Where a link of the message leads, with what its words say. */
export interface LinkSite {
  /** A web site's host (as the browser goes there: `xn--` for a name in another script), or an email address. */
  site: string;
  mail: boolean;
  /** The words links to it are written as, when they are not just its address. */
  words: string[];
  /** A site or address its words name, where it does not lead. */
  named: string | null;
  /** Only written as text, not as a link: the recipient's mail program may make it one. */
  bare: boolean;
}

/** What to look at before an agent's message goes (ADR-0023 §11). */
export interface Reach {
  links: LinkSite[];
  /** Each picture's description, null when it has none. */
  pictures: (string | null)[];
}

/** Sites shown before "N more". */
const SITES_SHOWN = 6;
/** Words longer than this are cut. */
const WORDS_SHOWN = 60;

// What mail programs make a link of when it is written as text: an address
// with its scheme or starting www., and an email address.
const WEB_TEXT = /\b(?:https?:\/\/|www\.)[^\s<>"'()]+[^\s<>"'().,;:!?]/giu;
const MAIL_TEXT = /[\p{L}\p{N}._%+-]+@(?:[\p{L}\p{N}-]+\.)+[\p{L}]{2,}/giu;
// Words that are a host name and nothing else, a path after it at most.
const HOST_WORDS = /^(?:[\p{L}\p{N}-]+\.)+[\p{L}]{2,}(?:[/:?#]\S*)?$/iu;

/** The host a web address goes to, as the browser writes it; null for any other kind. */
function webHost(address: string): string | null {
  try {
    const url = new URL(/^[a-z][a-z0-9+.-]*:/i.test(address) ? address : `http://${address}`);
    return url.protocol === "http:" || url.protocol === "https:" ? url.hostname.toLowerCase() : null;
  } catch {
    return null;
  }
}

/** A link's own address, scheme and all; null when a click on it opens no web page. */
function linkUrl(href: string): URL | null {
  try {
    const url = new URL(href);
    return url.protocol === "http:" || url.protocol === "https:" ? url : null;
  } catch {
    return null;
  }
}

/** The address an email link writes to. */
function mailAddress(href: string): string {
  const address = href.slice("mailto:".length).split("?")[0];
  try {
    return decodeURIComponent(address).trim().toLowerCase();
  } catch {
    return address.trim().toLowerCase();
  }
}

/** One site: the same host, give or take `www.`, or one inside the other (shop.example.org in example.org). */
function sameSite(a: string, b: string): boolean {
  const [x, y] = [a.replace(/^www\./, ""), b.replace(/^www\./, "")];
  return x === y || x.endsWith(`.${y}`) || y.endsWith(`.${x}`);
}

/** A link's path as words, lower case; as written when it does not decode. */
function pathOf(url: URL): string {
  try {
    return decodeURIComponent(url.pathname).toLowerCase();
  } catch {
    return url.pathname.toLowerCase();
  }
}

/**
 * The site or address a link's words name, if they name one: what the reader
 * takes the link for. Words that only name the file it leads to (report.pdf
 * for …/report.pdf) name no site.
 */
function namedBy(words: string, href: URL | null): { site: string; mail: boolean } | null {
  const mail = words.match(new RegExp(MAIL_TEXT.source, "iu"));
  if (mail) return { site: mail[0].toLowerCase(), mail: true };
  const web = words.match(new RegExp(WEB_TEXT.source, "iu"));
  if (web) {
    const host = webHost(web[0]);
    return host ? { site: host, mail: false } : null;
  }
  const whole = words.trim();
  if (!HOST_WORDS.test(whole)) return null;
  const file = whole.toLowerCase();
  if (href && pathOf(href).endsWith(`/${file}`)) return null;
  const host = webHost(whole);
  return host ? { site: host, mail: false } : null;
}

/**
 * Every place the message's links lead, and its pictures (ADR-0023 §11), from
 * its HTML when it has some, else from its text. Sites whose words name
 * another come first, then links, then addresses only written as text.
 */
export function messageReach(html: string | null, text: string): Reach {
  const sites = new Map<string, LinkSite>();
  const add = (site: string, mail: boolean, bare: boolean, words: string | null, named: string | null) => {
    const key = `${mail ? "mail" : "web"}:${site}`;
    const known = sites.get(key) ?? { site, mail, words: [], named: null, bare: true };
    known.bare &&= bare;
    known.named ??= named;
    const said = words?.replace(/\s+/g, " ").trim();
    if (said && said.toLowerCase() !== site && !known.words.includes(said)) known.words.push(said);
    sites.set(key, known);
  };
  const fromText = (chunk: string) => {
    for (const [address] of chunk.matchAll(WEB_TEXT)) {
      const host = webHost(address);
      if (host) add(host, false, true, null, null);
    }
    for (const [address] of chunk.matchAll(MAIL_TEXT)) add(address.toLowerCase(), true, true, null, null);
  };
  const pictures: (string | null)[] = [];

  if (html === null) {
    fromText(text);
  } else {
    const body = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html").body;
    for (const link of body.querySelectorAll("a[href]")) {
      const href = (link.getAttribute("href") ?? "").trim();
      const words = link.textContent ?? "";
      if (href.toLowerCase().startsWith("mailto:")) {
        const address = mailAddress(href);
        const named = namedBy(words, null);
        const elsewhere = named && (!named.mail || named.site !== address) ? named.site : null;
        // Words that are its own address are not said twice.
        add(address, true, false, named ? null : words, elsewhere);
        continue;
      }
      const url = linkUrl(href);
      if (url === null) continue; // Opens no web page.
      const host = url.hostname.toLowerCase();
      const named = namedBy(words, url);
      const elsewhere = named && (named.mail || !sameSite(named.site, host)) ? named.site : null;
      add(host, false, false, named ? null : words, elsewhere);
    }
    // Addresses written as text, outside any link.
    const walker = body.ownerDocument.createTreeWalker(body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (!node.parentElement?.closest("a")) fromText(node.textContent ?? "");
    }
    for (const picture of body.querySelectorAll("img")) {
      pictures.push(picture.getAttribute("alt")?.trim() || null);
    }
  }
  const rank = (site: LinkSite) => (site.named !== null ? 0 : site.bare ? 2 : 1);
  const links = [...sites.values()].sort((a, b) => rank(a) - rank(b));
  return { links, pictures };
}

/** Where a file an agent added came from, in words; null for one the person added. */
function useOrigin(file: DraftAttachment): string | null {
  const origin = file.agent ?? null;
  const messageId = origin?.kind === "message" ? origin.message_id : null;
  const [from, setFrom] = useState<{ who: string; when: string } | null>(null);
  useEffect(() => {
    if (messageId === null) return;
    let live = true;
    getMessage(messageId).then(
      (detail) => {
        if (live) setFrom({ who: personName(detail.message.from), when: dayDate(detail.message.sent_at ?? detail.message.received_at) });
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [messageId]);
  if (origin === null) return null;
  if (origin.kind === "message") {
    return from
      ? t("Copied by an agent from {who}'s message of {when}", from)
      : t("Copied by an agent from a message in your mail");
  }
  return origin.said ? t("Sent by an agent, which says it read it from {place}", { place: origin.said }) : t("Sent by an agent");
}

function FileRow({ file }: { file: DraftAttachment }) {
  const origin = useOrigin(file);
  return (
    <li className={file.agent ? "agent" : undefined}>
      <Icon name={file.agent ? "agent" : "paperclip"} size={13} />
      <span className="send-card-file">
        <span>
          {file.name}{" "}
          <span className="muted">
            {fileKind(file.name, file.mime)} · {fileSize(file.size)}
          </span>
        </span>
        {origin && <span className="muted small">{origin}</span>}
      </span>
    </li>
  );
}

const cut = (words: string) => (words.length > WORDS_SHOWN ? `${words.slice(0, WORDS_SHOWN)}…` : words);

function SiteRow({ site }: { site: LinkSite }) {
  return (
    <li className={site.named !== null ? "warned" : undefined}>
      <Icon name={site.named !== null ? "warning" : site.mail ? "mail" : "link"} size={13} />
      <span className="send-card-site">
        <strong>{site.site}</strong>
        {site.words.length > 0 && <span className="muted"> {site.words.map((words) => t("“{words}”", { words: cut(words) })).join(", ")}</span>}
        {site.named !== null && (
          <span className="send-card-named small">{t("Its words say {named}, but it leads to {site}.", { named: site.named, site: site.site })}</span>
        )}
        {site.bare && <span className="muted small">{t("Written as text: the recipient's mail program may make it a link.")}</span>}
      </span>
    </li>
  );
}

/**
 * What an agent asked to send, on the card where the person approves it
 * (ADR-0023 §11): who it goes to, the message as the recipient's mail program
 * will show it (built and rendered by the daemon, in the reading pane's
 * sandboxed frame), where each link leads, each picture's description, and
 * each file's type, size and origin.
 */
export function SendCard({ draft }: { draft: Draft }) {
  const dark = useDark();
  const frame = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState<number | null>(null);
  const [allSites, setAllSites] = useState(false);
  // The frame says how tall the message is (mail_frame.rs); past a screenful it scrolls inside.
  useEffect(() => {
    const heard = (event: MessageEvent) => {
      if (!frame.current || event.source !== frame.current.contentWindow) return;
      const tall = (event.data as { regardsMailHeight?: unknown } | null)?.regardsMailHeight;
      if (typeof tall === "number" && Number.isFinite(tall)) setHeight(Math.min(Math.max(Math.ceil(tall), 40), 480));
    };
    window.addEventListener("message", heard);
    return () => window.removeEventListener("message", heard);
  }, []);
  const reach = messageReach(draft.html, draft.body);
  // A picture in the text shows in the message; a file beside it is listed.
  const files = draft.attachments.filter((file) => !file.content_id);
  const fromAgent = files.some((file) => file.agent);
  const sites = allSites ? reach.links : reach.links.slice(0, SITES_SHOWN);
  const described = reach.pictures.filter((description): description is string => description !== null);
  const undescribed = reach.pictures.length - described.length;

  return (
    <div className="hold-draft send-card">
      <dl>
        <dt>{t("From")}</dt>
        <dd>{peopleFull([draft.from])}</dd>
        <dt>{t("To")}</dt>
        <dd>{peopleFull(draft.to) || "nobody"}</dd>
        {draft.cc.length > 0 && (
          <>
            <dt>{t("Cc")}</dt>
            <dd>{peopleFull(draft.cc)}</dd>
          </>
        )}
        {draft.bcc.length > 0 && (
          <>
            <dt>{t("Bcc")}</dt>
            <dd>{peopleFull(draft.bcc)}</dd>
          </>
        )}
      </dl>
      <p className="hold-subject">{draft.subject || t("(no subject)")}</p>
      {draft.html !== null ? (
        <iframe
          // Loaded again when the draft or the theme changes.
          key={`${draft.updated_at}:${dark}`}
          ref={frame}
          className={dark ? "html-body dark send-card-message" : "html-body send-card-message"}
          style={height === null ? undefined : { height }}
          sandbox="allow-scripts"
          referrerPolicy="no-referrer"
          title={t("The message as it will be sent")}
          src={draftHtmlUrl(draft.id, dark)}
        />
      ) : (
        <pre className="hold-text">{draft.body}</pre>
      )}
      {reach.links.length > 0 && (
        <section className="send-card-part" aria-label={t("Where its links lead")}>
          <h5>{t("Where its links lead")}</h5>
          <ul className="send-card-list">
            {sites.map((site) => (
              <SiteRow key={`${site.mail}:${site.site}`} site={site} />
            ))}
          </ul>
          {reach.links.length > sites.length && (
            <button type="button" className="link" onClick={() => setAllSites(true)}>
              {tn(reach.links.length - sites.length, "1 more", "{count} more")}
            </button>
          )}
        </section>
      )}
      {reach.pictures.length > 0 && (
        <p className="send-card-pictures muted small">
          <Icon name="image" size={13} />
          <span>
            {/* Whole: the message shows the picture, not these words, which go with it. */}
            {described.map((description) => t("“{words}”", { words: description })).join(", ")}
            {described.length > 0 && undescribed > 0 && " · "}
            {undescribed > 0 && tn(undescribed, "1 picture without a description", "{count} pictures without a description")}
          </span>
        </p>
      )}
      {files.length > 0 && (
        <ul className="hold-files send-card-files">
          {files.map((file) => (
            <FileRow key={file.id} file={file} />
          ))}
        </ul>
      )}
      {fromAgent && (
        <p className="send-card-why small">
          <Icon name="agent" size={13} />
          <span>{t("An agent added a file, so this send waits for you even when agents' sends go by themselves.")}</span>
        </p>
      )}
    </div>
  );
}
