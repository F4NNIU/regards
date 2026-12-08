import { FR } from "./i18n-fr";
import { ZH } from "./i18n-zh";
import { getPrefs } from "./prefs";

/**
 * The app's words in its language. The English text is the key, so the code
 * reads as it shows: `t("Mark read")`, `t("Saved: “{name}”", { name })`, and
 * `tn(count, "1 message", "{count} messages")` for a count. A language's
 * table gives each its translation; what it lacks stays in English.
 */
export type Spoken = "en" | "fr" | "zh";

/**
 * A translation: one text, or a count's forms (`one` for 0 and 1 in French).
 * Chinese has no plural: one text, with its `{count}`.
 */
export type Entry = string | { one: string; other: string };

const TABLES: Record<Exclude<Spoken, "en">, Record<string, Entry>> = { fr: FR, zh: ZH };

/** Each language as a locale, for dates and numbers and the page's `lang`: Chinese is Simplified Chinese. */
const LOCALES: Record<Spoken, string> = { en: "en", fr: "fr", zh: "zh-CN" };

/**
 * Whether `locale` (a BCP 47 tag, such as navigator.language) writes Simplified
 * Chinese: zh-CN, zh-SG, zh-Hans-…, or a bare zh. Not zh-TW, zh-HK, zh-MO or
 * zh-Hant-…, written in traditional characters.
 */
export function simplifiedChinese(locale: string): boolean {
  const [language, ...rest] = locale.toLowerCase().replace(/_/g, "-").split("-");
  if (language !== "zh") return false;
  if (rest.includes("hans")) return true;
  if (rest.includes("hant")) return false;
  return !rest.some((part) => part === "tw" || part === "hk" || part === "mo");
}

/** Whether the system's locale speaks `language`: French in any country, Chinese only in simplified characters. */
const systemSpeaks = (language: Spoken) =>
  language === "zh" ? simplifiedChinese(navigator.language) : navigator.language.toLowerCase().startsWith(language);

/** The language the app speaks: the one chosen, or the system's when it is French or Simplified Chinese. */
export function spoken(): Spoken {
  const chosen = getPrefs().language;
  if (chosen === "en" || chosen === "fr" || chosen === "zh") return chosen;
  if (systemSpeaks("fr")) return "fr";
  return systemSpeaks("zh") ? "zh" : "en";
}

/** For dates and numbers: the system's own locale when it speaks the app's language (fr-CH, say), or the language's (zh-CN). */
export function appLocale(): string {
  const language = spoken();
  return systemSpeaks(language) ? navigator.language : LOCALES[language];
}

/** The page's `lang`, for screen readers, spelling and the fonts of Chinese characters: zh-CN for Chinese. */
export function spokenTag(): string {
  return LOCALES[spoken()];
}

const fill = (text: string, values: Record<string, string | number>) =>
  text.replace(/\{(\w+)\}/g, (all, name: string) => (name in values ? String(values[name]) : all));

/** `text` (English) in the app's language, with its `{name}`s filled in. */
export function t(text: string, values: Record<string, string | number> = {}): string {
  const language = spoken();
  const entry = language === "en" ? undefined : TABLES[language][text];
  return fill(typeof entry === "object" ? entry.other : (entry ?? text), values);
}

/**
 * `text` where English uses one word for two things (Archive the verb and
 * Archive the folder): the table keys it as `context|text`; English shows
 * `text`.
 */
export function tc(context: string, text: string, values: Record<string, string | number> = {}): string {
  const language = spoken();
  const entry = language === "en" ? undefined : TABLES[language][`${context}|${text}`];
  return fill(typeof entry === "object" ? entry.other : (entry ?? text), values);
}

/**
 * A sentence about a count: `one` (English, for 1) or `other` (English, the
 * key), as the app's language counts; `{count}` is the number, written as
 * there.
 */
export function tn(count: number, one: string, other: string, values: Record<string, string | number> = {}): string {
  const language = spoken();
  const all = { count: count.toLocaleString(appLocale()), ...values };
  const entry = language === "en" ? undefined : TABLES[language][other];
  if (entry === undefined) return fill(count === 1 ? one : other, all);
  if (typeof entry === "string") return fill(entry, all);
  return fill(new Intl.PluralRules(language).select(count) === "one" ? entry.one : entry.other, all);
}
