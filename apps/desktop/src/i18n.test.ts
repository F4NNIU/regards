// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { FR } from "./i18n-fr";
import { ZH } from "./i18n-zh";
import { type Entry, appLocale, simplifiedChinese, spoken, spokenTag, t, tc, tn } from "./i18n";
import { setPrefs } from "./prefs";

/** The system's language as the window reports it, until the test ends. */
const systemLanguage = (language: string) => Object.defineProperty(navigator, "language", { value: language, configurable: true });

afterEach(() => {
  setPrefs({ language: "en" });
  // Back to jsdom's own (on Navigator's prototype).
  delete (navigator as { language?: string }).language;
});

describe("the app's words", () => {
  it("are the English text until another language is chosen, with their names filled in", () => {
    expect(t("Saved: “{name}” is in the sidebar", { name: "Receipts" })).toBe("Saved: “Receipts” is in the sidebar");
    expect(tn(1, "1 message", "{count} messages")).toBe("1 message");
    expect(tn(1200, "1 message", "{count} messages")).toMatch(/^1.?200 messages$/);
  });

  it("are French where the table has them, English where it does not yet", () => {
    setPrefs({ language: "fr" });
    expect(t("Mark read")).toBe(FR["Mark read"]);
    expect(t("A sentence nobody translated")).toBe("A sentence nobody translated");
  });

  it("count as French does: 0 and 1 are singular", () => {
    setPrefs({ language: "fr" });
    const forms = FR["{count} messages selected"];
    expect(typeof forms).toBe("object");
    expect(tn(0, "1 message selected", "{count} messages selected")).toBe("0 message sélectionné");
    expect(tn(1, "1 message selected", "{count} messages selected")).toBe("1 message sélectionné");
    expect(tn(3, "1 message selected", "{count} messages selected")).toBe("3 messages sélectionnés");
  });

  it("are Simplified Chinese where chosen, English where the table has nothing", () => {
    setPrefs({ language: "zh" });
    expect(t("Mark read")).toBe("标为已读");
    expect(t("Saved: “{name}” is in the sidebar", { name: "Receipts" })).toBe("已保存：“Receipts”已在侧边栏中");
    expect(t("A sentence nobody translated")).toBe("A sentence nobody translated");
  });

  it("count as Chinese does: one form for every number", () => {
    setPrefs({ language: "zh" });
    expect(tn(0, "1 message selected", "{count} messages selected")).toBe("已选择 0 封邮件");
    expect(tn(1, "1 message selected", "{count} messages selected")).toBe("已选择 1 封邮件");
    expect(tn(1200, "1 message selected", "{count} messages selected")).toBe("已选择 1,200 封邮件");
  });
});

describe("a word English uses for two things", () => {
  it("is told apart by its context", () => {
    expect(tc("folder", "Archive")).toBe("Archive");
    setPrefs({ language: "fr" });
    expect(tc("folder", "Archive")).toBe("Archives");
    expect(t("Archive")).toBe("Archiver");
    setPrefs({ language: "zh" });
    expect(tc("folder", "Archive")).toBe("归档");
    expect(t("Archive")).toBe("归档");
  });
});

describe("the language like this computer", () => {
  it("is French on a French system, in any country", () => {
    setPrefs({ language: "system" });
    systemLanguage("fr-CH");
    expect(spoken()).toBe("fr");
    expect(appLocale()).toBe("fr-CH");
  });

  it("is Chinese on a system in simplified characters, with its dates", () => {
    setPrefs({ language: "system" });
    for (const language of ["zh-CN", "zh-SG", "zh-Hans", "zh-Hans-HK", "zh"]) {
      systemLanguage(language);
      expect(spoken(), language).toBe("zh");
      expect(appLocale(), language).toBe(language);
      expect(spokenTag(), language).toBe("zh-CN");
    }
  });

  it("is English on a system in traditional characters, or in another language", () => {
    setPrefs({ language: "system" });
    for (const language of ["zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-Hant-CN", "en-GB", "de-CH", "ja-JP"]) {
      systemLanguage(language);
      expect(spoken(), language).toBe("en");
    }
  });

  it("gives way to the one chosen: Chinese dates are mainland China's unless the system writes simplified Chinese", () => {
    setPrefs({ language: "zh" });
    systemLanguage("zh-TW");
    expect(spoken()).toBe("zh");
    expect(appLocale()).toBe("zh-CN");
    systemLanguage("en-US");
    expect(appLocale()).toBe("zh-CN");
    systemLanguage("zh-SG");
    expect(appLocale()).toBe("zh-SG");
    setPrefs({ language: "en" });
    systemLanguage("zh-CN");
    expect(spoken()).toBe("en");
    expect(appLocale()).toBe("en");
  });

  it("reads simplified Chinese from the locale's script and region", () => {
    expect(simplifiedChinese("zh-CN")).toBe(true);
    expect(simplifiedChinese("zh_CN")).toBe(true);
    expect(simplifiedChinese("ZH-sg")).toBe(true);
    expect(simplifiedChinese("zh-Hans-MO")).toBe(true);
    expect(simplifiedChinese("zh-TW")).toBe(false);
    expect(simplifiedChinese("zh-Hant")).toBe(false);
    expect(simplifiedChinese("zu-ZA")).toBe(false);
    expect(simplifiedChinese("")).toBe(false);
  });
});

/** The `{name}`s of a text. */
const names = (text: string) => new Set([...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]));
const forms = (entry: Entry) => (typeof entry === "string" ? [entry] : [entry.one, entry.other]);

describe("the French table", () => {
  it("keeps the names of the English text: each one, and no other", () => {
    for (const [english, french] of Object.entries(FR)) {
      const wanted = names(english);
      for (const form of forms(french)) {
        const used = names(form);
        for (const name of used) expect(wanted.has(name), `${english} → ${form}: {${name}}`).toBe(true);
        for (const name of wanted) if (name !== "count" || typeof french === "string") expect(used.has(name), `${english} → ${form}: no {${name}}`).toBe(true);
      }
    }
  });

  it("says every text the app writes with t() or tn()", () => {
    const sources: Record<string, string> = import.meta.glob(["./**/*.{ts,tsx}", "!./**/*.test.*", "!./i18n-fr.ts", "!./i18n-zh.ts"], {
      query: "?raw",
      import: "default",
      eager: true,
    });
    const missing: string[] = [];
    for (const [file, source] of Object.entries(sources)) {
      // Code only: an example in a comment is not something the app shows.
      const code = source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
      const texts = [
        ...[...code.matchAll(/\bt\(\s*"((?:[^"\\]|\\.)*)"/g)].map((match) => match[1]),
        // tn(count, one, other): the table keys it by `other`.
        ...[...code.matchAll(/\btn\([^,()]+,\s*"(?:[^"\\]|\\.)*",\s*"((?:[^"\\]|\\.)*)"/g)].map((match) => match[1]),
      ];
      for (const text of texts) {
        const english = JSON.parse(`"${text}"`) as string;
        if (!(english in FR)) missing.push(`${file}: ${english}`);
      }
    }
    expect(missing).toEqual([]);
  });
});

describe("the Chinese table", () => {
  it("says every text the French table says, and no other", () => {
    expect(Object.keys(ZH).sort()).toEqual(Object.keys(FR).sort());
  });

  it("keeps exactly the names of the English text, {count} too", () => {
    for (const [english, chinese] of Object.entries(ZH)) {
      for (const form of forms(chinese)) {
        expect([...names(form)].sort(), `${english} → ${form}`).toEqual([...names(english)].sort());
      }
    }
  });

  it("is written in Chinese, with Chinese punctuation", () => {
    for (const [english, chinese] of Object.entries(ZH)) {
      for (const form of forms(chinese)) {
        // No ASCII sentence punctuation right after a Chinese character.
        expect(form, english).not.toMatch(/[一-鿿][,;!?]/);
        expect(form, english).not.toMatch(/[一-鿿]:(?!\/)/);
        // No space between two Chinese characters.
        expect(form, english).not.toMatch(/[一-鿿] [一-鿿]/);
      }
    }
  });
});
