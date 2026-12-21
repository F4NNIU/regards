//! What the shell writes itself (the tray, notifications, dialogs) in the
//! window's language: English, or French or Simplified Chinese once the
//! window says so (Settings › General › Language). Kept with the other
//! desktop settings, so the tray speaks it before the window opens.

use std::sync::atomic::{AtomicU8, Ordering};

/// The languages the shell speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Language {
    English,
    French,
    Chinese,
}

impl Language {
    /// The window's `en`, `fr` or `zh`; English for anything else.
    fn from_code(code: &str) -> Self {
        match code {
            "fr" => Self::French,
            "zh" => Self::Chinese,
            _ => Self::English,
        }
    }

    /// Each English text and its translation; none for English.
    fn table(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::English => &[],
            Self::French => FR,
            Self::Chinese => ZH,
        }
    }

    /// Whether a count of `n` takes the first form: 1 in English, 0 and 1
    /// in French. Chinese has no plural: its two forms say the same.
    fn singular(self, n: usize) -> bool {
        match self {
            Self::French => n <= 1,
            Self::English | Self::Chinese => n == 1,
        }
    }
}

static LANGUAGE: AtomicU8 = AtomicU8::new(Language::English as u8);

/// The window's language: French (`fr`), Simplified Chinese (`zh`), or
/// English for anything else.
pub(crate) fn set(language: &str) {
    LANGUAGE.store(Language::from_code(language) as u8, Ordering::SeqCst);
}

fn language() -> Language {
    let stored = LANGUAGE.load(Ordering::SeqCst);
    [Language::French, Language::Chinese]
        .into_iter()
        .find(|language| *language as u8 == stored)
        .unwrap_or(Language::English)
}

/// `english` in the shell's language.
pub(crate) fn tr(english: &'static str) -> &'static str {
    translate(english, language())
}

/// `english` with its `{name}`s filled in, in the shell's language.
pub(crate) fn tr_with(english: &'static str, values: &[(&str, &str)]) -> String {
    fill(tr(english), values)
}

/// A count's text: `one` (English, for 1) or `many` (English, the key),
/// as the shell's language counts (in French, 0 and 1 take the first;
/// Chinese says both alike); `{count}` is the number.
pub(crate) fn count(n: usize, one: &'static str, many: &'static str) -> String {
    counted(n, one, many, language())
}

fn translate(english: &'static str, language: Language) -> &'static str {
    language
        .table()
        .iter()
        .find(|(key, _)| *key == english)
        .map_or(english, |(_, translated)| translated)
}

fn counted(n: usize, one: &'static str, many: &'static str, language: Language) -> String {
    let form = if language.singular(n) { one } else { many };
    fill(translate(form, language), &[("count", &n.to_string())])
}

fn fill(text: &str, values: &[(&str, &str)]) -> String {
    values.iter().fold(text.to_owned(), |text, (name, value)| {
        text.replace(&format!("{{{name}}}"), value)
    })
}

/// The shell's French: each English text and its translation. French
/// typography: a narrow no-break space before ? ! ; and a no-break space
/// before :.
const FR: &[(&str, &str)] = &[
    // The tray.
    ("Open Regards", "Ouvrir Regards"),
    ("Run in the background", "Tourner en arrière-plan"),
    ("Show notifications", "Afficher les notifications"),
    ("Quit Regards", "Quitter Regards"),
    ("Regards is still running", "Regards tourne toujours"),
    (
        "It stays in the tray so snoozed mail comes back and scheduled messages go. Quit it from the tray icon.",
        "Il reste dans la zone de notification pour que les messages reportés reviennent et que les envois programmés partent. Quittez-le depuis son icône.",
    ),
    (
        "It stays in the menu bar so snoozed mail comes back and scheduled messages go. Quit it from the menu bar icon.",
        "Il reste dans la barre des menus pour que les messages reportés reviennent et que les envois programmés partent. Quittez-le depuis son icône.",
    ),
    // Quitting with work waiting.
    ("Quit Regards?", "Quitter Regards\u{202f}?"),
    ("Quit", "Quitter"),
    ("Keep running", "Continuer"),
    ("1 message to send", "{count} message à envoyer"),
    ("{count} messages to send", "{count} messages à envoyer"),
    ("1 snoozed message", "{count} message reporté"),
    ("{count} snoozed messages", "{count} messages reportés"),
    ("1 reminder", "{count} rappel"),
    ("{count} reminders", "{count} rappels"),
    (
        "{list} is waiting. Regards sends messages and brings mail back only while it runs: after you quit, they wait until you open it again.",
        "{list} attend. Regards n’envoie les messages et ne ramène le courrier que pendant qu’il tourne\u{a0}: après l’avoir quitté, ils attendent sa réouverture.",
    ),
    (
        "{list} are waiting. Regards sends messages and brings mail back only while it runs: after you quit, they wait until you open it again.",
        "{list} attendent. Regards n’envoie les messages et ne ramène le courrier que pendant qu’il tourne\u{a0}: après l’avoir quitté, ils attendent sa réouverture.",
    ),
    ("{first} and {last}", "{first} et {last}"),
    // Notifications.
    ("(no subject)", "(sans objet)"),
    ("Back from snooze", "De retour après report"),
    ("No reply yet", "Toujours sans réponse"),
    ("To {who}: {subject}", "À {who}\u{a0}: {subject}"),
    ("Waiting in the Outbox", "En attente dans la boîte d’envoi"),
    (
        "“{subject}” was due while this computer was off. Send it now, or edit it.",
        "«\u{a0}{subject}\u{a0}» devait partir pendant que cet ordinateur était éteint. Envoyez-le maintenant, ou modifiez-le.",
    ),
    ("Not sent", "Non envoyé"),
    (
        "“{subject}” to {who}. The Outbox says why.",
        "«\u{a0}{subject}\u{a0}» à {who}. La boîte d’envoi dit pourquoi.",
    ),
    ("It may not have been sent", "Il n’a peut-être pas été envoyé"),
    (
        "“{subject}” to {who}. Check before sending it again.",
        "«\u{a0}{subject}\u{a0}» à {who}. Vérifiez avant de le renvoyer.",
    ),
    ("Not saved in Sent", "Pas enregistré dans Envoyés"),
    (
        "“{subject}” to {who} went, but no copy could be saved in Sent. The Outbox says why.",
        "«\u{a0}{subject}\u{a0}» à {who} est parti, mais aucune copie n’a pu être enregistrée dans Envoyés. La boîte d’envoi dit pourquoi.",
    ),
    ("An agent is waiting for you", "Un agent vous attend"),
    (
        "{subject}. Approve or reject it in Settings › Agents.",
        "{subject}. Approuvez ou refusez dans Paramètres › Agents.",
    ),
    ("An agent is sending a message", "Un agent envoie un message"),
    (
        "“{subject}” to {who}. Call it back from the Outbox before it goes.",
        "«\u{a0}{subject}\u{a0}» à {who}. Rappelez-le depuis la boîte d’envoi avant son départ.",
    ),
    ("An agent asks for access", "Un agent demande un accès"),
    ("An agent", "Un agent"),
    (
        "{who} asks for access to {subject}. Answer in Settings › Agents.",
        "{who} demande l’accès à {subject}. Répondez dans Paramètres › Agents.",
    ),
    (
        "{who} asks for access to your mail. Answer in Settings › Agents.",
        "{who} demande l’accès à votre messagerie. Répondez dans Paramètres › Agents.",
    ),
    ("1 new message", "{count} nouveau message"),
    ("{count} new messages", "{count} nouveaux messages"),
    ("1 back from snooze", "{count} de retour après report"),
    ("{count} back from snooze", "{count} de retour après report"),
    (
        "1 message waiting in the Outbox",
        "{count} message en attente dans la boîte d’envoi",
    ),
    (
        "{count} messages waiting in the Outbox",
        "{count} messages en attente dans la boîte d’envoi",
    ),
    ("1 message not sent", "{count} message non envoyé"),
    ("{count} messages not sent", "{count} messages non envoyés"),
    (
        "1 sent message not saved in Sent",
        "{count} message envoyé non enregistré dans Envoyés",
    ),
    (
        "{count} sent messages not saved in Sent",
        "{count} messages envoyés non enregistrés dans Envoyés",
    ),
    ("1 agent request waiting for you", "{count} demande d’agent vous attend"),
    (
        "{count} agent requests waiting for you",
        "{count} demandes d’agents vous attendent",
    ),
    ("1 message an agent is sending", "{count} message qu’un agent envoie"),
    (
        "{count} messages an agent is sending",
        "{count} messages qu’un agent envoie",
    ),
    ("{one} and {two}", "{one} et {two}"),
    ("{one} and {count} others", "{one} et {count} autres"),
    // Updates.
    ("Regards {version} is available", "Regards {version} est disponible"),
    (
        "Open Settings › Support to download it.",
        "Ouvrez Paramètres › Assistance pour la télécharger.",
    ),
    (
        "Open Settings › Support to install it.",
        "Ouvrez Paramètres › Assistance pour l’installer.",
    ),
    // File dialogs.
    ("Save attachment", "Enregistrer la pièce jointe"),
    ("Save all attachments in", "Enregistrer toutes les pièces jointes dans"),
    ("Attach files", "Joindre des fichiers"),
    ("Import contacts", "Importer des contacts"),
    ("Save contact", "Enregistrer le contact"),
    ("Contacts (vCard)", "Contacts (vCard)"),
];

/// The shell's Simplified Chinese: a text for each French one, with the
/// same `{names}`. Full-width punctuation; Chinese has no plural, so a
/// count's two forms say the same. Also ", ", what goes between the items
/// of a list (English and French keep the comma).
const ZH: &[(&str, &str)] = &[
    // The tray.
    ("Open Regards", "打开 Regards"),
    ("Run in the background", "在后台运行"),
    ("Show notifications", "显示通知"),
    ("Quit Regards", "退出 Regards"),
    ("Regards is still running", "Regards 仍在运行"),
    (
        "It stays in the tray so snoozed mail comes back and scheduled messages go. Quit it from the tray icon.",
        "它会留在系统托盘中，让稍后提醒的邮件按时回来、定时邮件按时发出。如需退出，请使用托盘图标。",
    ),
    (
        "It stays in the menu bar so snoozed mail comes back and scheduled messages go. Quit it from the menu bar icon.",
        "它会留在菜单栏中，让稍后提醒的邮件按时回来、定时邮件按时发出。如需退出，请使用菜单栏图标。",
    ),
    // Quitting with work waiting.
    ("Quit Regards?", "要退出 Regards 吗？"),
    ("Quit", "退出"),
    ("Keep running", "继续运行"),
    ("1 message to send", "{count} 封待发送的邮件"),
    ("{count} messages to send", "{count} 封待发送的邮件"),
    ("1 snoozed message", "{count} 封稍后提醒的邮件"),
    ("{count} snoozed messages", "{count} 封稍后提醒的邮件"),
    ("1 reminder", "{count} 条提醒"),
    ("{count} reminders", "{count} 条提醒"),
    (
        "{list} is waiting. Regards sends messages and brings mail back only while it runs: after you quit, they wait until you open it again.",
        "{list}正在等待。Regards 只在运行时发送邮件、让邮件按时回来：退出后，这些事项会等到你再次打开它时才执行。",
    ),
    (
        "{list} are waiting. Regards sends messages and brings mail back only while it runs: after you quit, they wait until you open it again.",
        "{list}正在等待。Regards 只在运行时发送邮件、让邮件按时回来：退出后，这些事项会等到你再次打开它时才执行。",
    ),
    ("{first} and {last}", "{first}和{last}"),
    (", ", "、"),
    // Notifications.
    ("(no subject)", "（无主题）"),
    ("Back from snooze", "稍后提醒的邮件已回来"),
    ("No reply yet", "尚无回复"),
    ("To {who}: {subject}", "发给{who}：{subject}"),
    ("Waiting in the Outbox", "在发件箱中等待"),
    (
        "“{subject}” was due while this computer was off. Send it now, or edit it.",
        "“{subject}”原定在这台电脑关机期间发出。现在发送，或进行编辑。",
    ),
    ("Not sent", "未发送"),
    (
        "“{subject}” to {who}. The Outbox says why.",
        "发给{who}的“{subject}”。原因见发件箱。",
    ),
    ("It may not have been sent", "可能未发送"),
    (
        "“{subject}” to {who}. Check before sending it again.",
        "发给{who}的“{subject}”。重新发送前请先确认。",
    ),
    ("Not saved in Sent", "未保存到“已发送”"),
    (
        "“{subject}” to {who} went, but no copy could be saved in Sent. The Outbox says why.",
        "发给{who}的“{subject}”已发出，但无法在“已发送”中保存副本。原因见发件箱。",
    ),
    ("An agent is waiting for you", "有智能体在等你"),
    (
        "{subject}. Approve or reject it in Settings › Agents.",
        "{subject}。请在“设置 › 智能体”中批准或拒绝。",
    ),
    ("An agent is sending a message", "有智能体正在发送邮件"),
    (
        "“{subject}” to {who}. Call it back from the Outbox before it goes.",
        "发给{who}的“{subject}”。可在发出前从发件箱撤回。",
    ),
    ("An agent asks for access", "有智能体请求访问权限"),
    ("An agent", "一个智能体"),
    (
        "{who} asks for access to {subject}. Answer in Settings › Agents.",
        "{who} 请求访问 {subject}。请在“设置 › 智能体”中答复。",
    ),
    (
        "{who} asks for access to your mail. Answer in Settings › Agents.",
        "{who} 请求访问你的邮件。请在“设置 › 智能体”中答复。",
    ),
    ("1 new message", "{count} 封新邮件"),
    ("{count} new messages", "{count} 封新邮件"),
    ("1 back from snooze", "{count} 封稍后提醒的邮件已回来"),
    ("{count} back from snooze", "{count} 封稍后提醒的邮件已回来"),
    ("1 message waiting in the Outbox", "{count} 封邮件在发件箱中等待"),
    ("{count} messages waiting in the Outbox", "{count} 封邮件在发件箱中等待"),
    ("1 message not sent", "{count} 封邮件未发送"),
    ("{count} messages not sent", "{count} 封邮件未发送"),
    ("1 sent message not saved in Sent", "{count} 封已发邮件未保存到“已发送”"),
    (
        "{count} sent messages not saved in Sent",
        "{count} 封已发邮件未保存到“已发送”",
    ),
    ("1 agent request waiting for you", "{count} 个智能体请求在等你"),
    ("{count} agent requests waiting for you", "{count} 个智能体请求在等你"),
    ("1 message an agent is sending", "智能体正在发送 {count} 封邮件"),
    ("{count} messages an agent is sending", "智能体正在发送 {count} 封邮件"),
    ("{one} and {two}", "{one}和{two}"),
    ("{one} and {count} others", "{one}及另外 {count} 人"),
    // Updates: found in Settings › Support.
    ("Regards {version} is available", "Regards {version} 已发布"),
    ("Open Settings › Support to download it.", "打开“设置 › 支持”即可下载。"),
    ("Open Settings › Support to install it.", "打开“设置 › 支持”即可安装。"),
    // File dialogs.
    ("Save attachment", "保存附件"),
    ("Save all attachments in", "将所有附件保存到"),
    ("Attach files", "添加附件"),
    ("Import contacts", "导入联系人"),
    ("Save contact", "保存联系人"),
    ("Contacts (vCard)", "联系人（vCard）"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_stays_and_french_is_found() {
        assert_eq!(translate("Open Regards", Language::English), "Open Regards");
        assert_eq!(translate("Open Regards", Language::French), "Ouvrir Regards");
        assert_eq!(translate("Something new", Language::French), "Something new");
    }

    #[test]
    fn chinese_is_found() {
        assert_eq!(translate("Open Regards", Language::Chinese), "打开 Regards");
        assert_eq!(translate("Something new", Language::Chinese), "Something new");
        // Between a list's items: Chinese has its own mark, the others the comma.
        assert_eq!(translate(", ", Language::Chinese), "、");
        assert_eq!(translate(", ", Language::French), ", ");
    }

    #[test]
    fn the_window_names_its_language() {
        assert_eq!(Language::from_code("en"), Language::English);
        assert_eq!(Language::from_code("fr"), Language::French);
        assert_eq!(Language::from_code("zh"), Language::Chinese);
        assert_eq!(Language::from_code("de"), Language::English);
    }

    #[test]
    fn counts_are_counted_as_each_language_does() {
        assert_eq!(
            counted(1, "1 reminder", "{count} reminders", Language::English),
            "1 reminder"
        );
        assert_eq!(
            counted(0, "1 reminder", "{count} reminders", Language::English),
            "0 reminders"
        );
        assert_eq!(
            counted(0, "1 reminder", "{count} reminders", Language::French),
            "0 rappel"
        );
        assert_eq!(
            counted(3, "1 reminder", "{count} reminders", Language::French),
            "3 rappels"
        );
        // Chinese has no plural: the same words for any count.
        assert_eq!(
            counted(0, "1 reminder", "{count} reminders", Language::Chinese),
            "0 条提醒"
        );
        assert_eq!(
            counted(1, "1 reminder", "{count} reminders", Language::Chinese),
            "1 条提醒"
        );
        assert_eq!(
            counted(3, "1 reminder", "{count} reminders", Language::Chinese),
            "3 条提醒"
        );
    }

    #[test]
    fn chinese_says_a_count_alike_for_one_and_many() {
        let counts = [
            ("1 message to send", "{count} messages to send"),
            ("1 snoozed message", "{count} snoozed messages"),
            ("1 reminder", "{count} reminders"),
            ("1 new message", "{count} new messages"),
            ("1 back from snooze", "{count} back from snooze"),
            (
                "1 message waiting in the Outbox",
                "{count} messages waiting in the Outbox",
            ),
            ("1 message not sent", "{count} messages not sent"),
            (
                "1 sent message not saved in Sent",
                "{count} sent messages not saved in Sent",
            ),
            (
                "1 agent request waiting for you",
                "{count} agent requests waiting for you",
            ),
            ("1 message an agent is sending", "{count} messages an agent is sending"),
        ];
        for (one, many) in counts {
            let said = translate(one, Language::Chinese);
            assert_ne!(said, one, "no Chinese for {one}");
            assert_eq!(said, translate(many, Language::Chinese), "{one} and {many}");
            assert!(said.contains("{count}"), "{one} → {said}: no {{count}}");
        }
    }

    #[test]
    fn every_french_text_has_a_chinese_one() {
        for (english, _) in FR {
            assert!(ZH.iter().any(|(key, _)| key == english), "no Chinese for {english}");
        }
    }

    #[test]
    fn every_translation_keeps_the_names_of_its_english_text() {
        let names = |text: &str| {
            let mut found: Vec<String> = text
                .split('{')
                .skip(1)
                .filter_map(|part| part.split_once('}').map(|(name, _)| name.to_owned()))
                .collect();
            found.sort();
            found
        };
        for (english, translated) in FR.iter().chain(ZH) {
            let wanted: Vec<String> = names(english).into_iter().filter(|name| name != "count").collect();
            let used: Vec<String> = names(translated).into_iter().filter(|name| name != "count").collect();
            assert_eq!(wanted, used, "{english} → {translated}");
        }
    }
}
