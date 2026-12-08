// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { FR } from "./i18n-fr";
import { ZH } from "./i18n-zh";
import { UNDONE, fromService } from "./i18n-daemon";
import { setPrefs } from "./prefs";

afterEach(() => setPrefs({ language: "en" }));

describe("what the background service writes", () => {
  it("stays as written in English", () => {
    expect(fromService("Archived (3 messages)")).toBe("Archived (3 messages)");
  });

  it("says its usual texts in French", () => {
    setPrefs({ language: "fr" });
    expect(fromService("Archived")).toBe("Archivé");
    expect(fromService("Archived (3 messages)")).toBe("Archivé (3 messages)");
    expect(fromService("Moved to Projects")).toBe("Déplacé dans Projects");
    expect(fromService("Marked 1 message read")).toBe("1 message marqué comme lu");
    expect(fromService("Marked 4 messages unread")).toBe("4 messages marqués comme non lus");
    expect(fromService("Send “Plans” to Ada, Bob and 3 others")).toBe("Envoyer « Plans » à Ada, Bob et 3 autres");
    expect(fromService("Delete 12 messages for good")).toBe("Supprimer définitivement 12 messages");
    // Anything else, as written.
    expect(fromService("Something new")).toBe("Something new");
  });

  it("has a French word for every undo word", () => {
    for (const word of UNDONE) expect(FR[`undo|${word}`], word).toBeTruthy();
  });

  it("says its usual texts in Chinese", () => {
    setPrefs({ language: "zh" });
    expect(fromService("Archived")).toBe("已归档");
    expect(fromService("Archived (3 messages)")).toBe("已归档 (3 封邮件)");
    expect(fromService("Moved to Projects")).toBe("已移到Projects");
    expect(fromService("Marked 1 message read")).toBe("已将 1 封邮件标为已读");
    expect(fromService("Flagged 2 messages")).toBe("已为 2 封邮件加旗标");
    expect(fromService("Send “Plans” to Ada, Bob and 3 others")).toBe("将“Plans”发送给Ada、Bob及另外 3 人");
    expect(fromService("Delete 12 messages for good")).toBe("永久删除 12 封邮件");
    expect(fromService("Something new")).toBe("Something new");
  });

  it("has a Chinese word for every undo word", () => {
    for (const word of UNDONE) expect(ZH[`undo|${word}`], word).toBeTruthy();
  });
});
