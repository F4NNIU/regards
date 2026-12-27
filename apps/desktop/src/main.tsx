import { invoke } from "@tauri-apps/api/core";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { Crash } from "./Crash";
import { composerWindowDraft } from "./compose";
import { refreshPhotos } from "./contacts";
import { ComposerWindow } from "./ComposerWindow";
import { ThreadWindow } from "./ThreadWindow";
import { threadWindowMessage } from "./thread-window";
import { applyTheme, savedTheme } from "./theme";
import "./styles.css";
import { spoken, spokenTag, t } from "./i18n";
import { installTooltips } from "./tooltips";

applyTheme(savedTheme());
installTooltips();
// Avatars show photos from the person's contacts, when a contacts server is connected.
void refreshPhotos();

// Screen readers and spelling follow the app's language.
document.documentElement.lang = spokenTag();
const root = document.getElementById("root");
if (!root) {
  throw new Error("missing #root element");
}

// A message in a window of its own (its label is compose-<draft id>): the composer alone.
const draftId = composerWindowDraft();
// A conversation in a window of its own (thread-<message id>): the reader alone.
const threadId = threadWindowMessage();
// The shell (tray, notifications, dialogs) speaks the window's language too.
if (draftId === null && threadId === null) invoke("set_language", { language: spoken() }).catch(() => {});
createRoot(root).render(
  <StrictMode>
    <Crash title={t("This window ran into a problem.")}>
      {draftId !== null ? <ComposerWindow draftId={draftId} /> : threadId !== null ? <ThreadWindow messageId={threadId} /> : <App />}
    </Crash>
  </StrictMode>,
);
