// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { FR } from "./i18n-fr";
import { ZH } from "./i18n-zh";
import { ERRORS_ALONE, UNDONE, WAITED_FOR, fromService, serviceError } from "./i18n-daemon";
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
    expect(fromService("Sorted by rules (2 messages)")).toBe("Classé par les règles (2 messages)");
    expect(fromService("Applied rule “Invoices”")).toBe("Règle «\u00a0Invoices\u00a0» appliquée");
    expect(fromService("Marked 1 message read")).toBe("1 message marqué comme lu");
    expect(fromService("Marked 4 messages unread")).toBe("4 messages marqués comme non lus");
    expect(fromService("Send “Plans” to Ada, Bob and 3 others")).toBe("Envoyer « Plans » à Ada, Bob et 3 autres");
    expect(fromService("Delete 12 messages for good")).toBe("Supprimer définitivement 12 messages");
    expect(fromService("New signature “Lumen”, the default for sam@home.example, sam@studio.example")).toBe(
      "Nouvelle signature «\u00a0Lumen\u00a0», par défaut pour sam@home.example, sam@studio.example",
    );
    expect(fromService("Delete your signature “Studio”")).toBe("Supprimer votre signature «\u00a0Studio\u00a0»");
    expect(fromService("No signature for sam@home.example")).toBe("Aucune signature pour sam@home.example");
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
    expect(fromService("Use “Short” for sam@home.example")).toBe("为 sam@home.example 使用“Short”");
    expect(fromService("Something new")).toBe("Something new");
  });

  it("has a Chinese word for every undo word", () => {
    for (const word of UNDONE) expect(ZH[`undo|${word}`], word).toBeTruthy();
  });
});

/** One of each error the service writes, word for word as its sources do. */
const ERRORS_SEEN = [
  "this file holds no contacts",
  "a contacts file is limited to 64 MB",
  "cannot read the file: Access is denied. (os error 5)",
  "the saved password is missing; remove the account and add it again",
  "the server refused the recipient tomas@herrera-tiles.example: the server said 550 5.1.1 no such mailbox",
  "the server refused the recipient tomas@herrera-tiles.example",
  "the server did not answer in time (connecting)",
  "the server did not answer in time (AUTHENTICATE)",
  "the system credential store is not available: no keyring",
  "could not save the result: database is locked",
  "could not read the message: no such file",
  "the sign-in with Microsoft has expired or was withdrawn; sign in again",
  "signing in with Google is not available in this version of Regards",
  "could not reach Google to renew the sign-in: dns error",
  "Microsoft did not renew the sign-in: invalid_grant",
  "the server refused the user name or password: [AUTHENTICATIONFAILED] Invalid credentials",
  "the server refused the sign-in: 535 5.7.3 Authentication unsuccessful",
  "the server's security certificate was not accepted: invalid peer certificate: Expired",
  "the server offers no encryption Regards can use: received fatal alert: HandshakeFailure",
  "this does not look like an IMAP server: unexpected greeting",
  "unexpected server behaviour: the server closed the connection",
  "cannot reach imap.example.org:993: No such host is known. (os error 11001)",
  "connection to imap.example.org:993 failed: connection reset",
  '"imap example" is not a valid server name',
  "cannot load the system certificates: no certificates found",
  "connection lost: broken pipe",
  "the message is larger than the server accepts (30000 KB, at most 25600 KB)",
  "the connection was lost while the server was accepting the message (broken pipe); it may or may not have been sent",
  "the connection was lost: broken pipe",
  "Microsoft offers no contacts server that Regards can use",
  "the contacts server answered with an error (500)",
  "the server did not answer in time (contacts server)",
];

describe("what went wrong, as the background service says it", () => {
  it("stays as written in English", () => {
    for (const error of ERRORS_SEEN) expect(serviceError(error)).toBe(error);
    expect(serviceError(null)).toBeNull();
  });

  it("is said in French, with what the server said kept as it said it", () => {
    setPrefs({ language: "fr" });
    expect(serviceError("the saved password is missing; remove the account and add it again")).toBe(
      "le mot de passe enregistré est introuvable ; supprimez le compte et ajoutez-le de nouveau",
    );
    expect(serviceError("the server refused the user name or password: [AUTHENTICATIONFAILED] Invalid credentials")).toBe(
      "le serveur a refusé le nom d’utilisateur ou le mot de passe : [AUTHENTICATIONFAILED] Invalid credentials",
    );
    expect(serviceError("the server refused the recipient tomas@herrera-tiles.example: the server said 550 5.1.1 no such mailbox")).toBe(
      "le serveur a refusé le destinataire tomas@herrera-tiles.example : le serveur a répondu 550 5.1.1 no such mailbox",
    );
    expect(serviceError("the server did not answer in time (connecting)")).toBe("le serveur n’a pas répondu à temps (connexion)");
    expect(serviceError("the server did not answer in time (AUTHENTICATE)")).toBe("le serveur n’a pas répondu à temps (AUTHENTICATE)");
    expect(serviceError("unexpected server behaviour: the server closed the connection")).toBe(
      "comportement inattendu du serveur : le serveur a fermé la connexion",
    );
    expect(serviceError("the sign-in with Microsoft has expired or was withdrawn; sign in again")).toBe(
      "la connexion à Microsoft a expiré ou a été retirée ; reconnectez-vous",
    );
    // Anything else, as written.
    expect(serviceError("Something new")).toBe("Something new");
  });

  it("knows every error it is shown in French and in Chinese", () => {
    for (const language of ["fr", "zh"] as const) {
      setPrefs({ language });
      for (const error of ERRORS_SEEN) expect(serviceError(error), `${language}: ${error}`).not.toBe(error);
      for (const error of ERRORS_ALONE) expect(serviceError(error), `${language}: ${error}`).not.toBe(error);
    }
    for (const text of ERRORS_ALONE) {
      expect(FR[text], text).toBeTruthy();
      expect(ZH[text], text).toBeTruthy();
    }
    for (const step of WAITED_FOR) {
      expect(FR[`waited for|${step}`], step).toBeTruthy();
      expect(ZH[`waited for|${step}`], step).toBeTruthy();
    }
  });

  it("is said in Chinese", () => {
    setPrefs({ language: "zh" });
    expect(serviceError("the saved password is missing; remove the account and add it again")).toBe("找不到已保存的密码；请移除该账户后重新添加");
    expect(serviceError("the server refused the user name or password: [AUTHENTICATIONFAILED] Invalid credentials")).toBe(
      "服务器拒绝了用户名或密码：[AUTHENTICATIONFAILED] Invalid credentials",
    );
    expect(serviceError("the server did not answer in time (connecting)")).toBe("服务器未及时响应（连接）");
  });
});
