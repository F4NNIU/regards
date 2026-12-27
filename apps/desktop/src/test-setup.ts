import { setPrefs } from "./prefs";

// Tests read the app in English, whatever language this computer is set to.
setPrefs({ language: "en" });

// How long a test waits for the page to show something. A wait ends as soon as
// it is there, so this costs nothing; the library's one second was too short
// on a computer busy building at the same time.
if (typeof document !== "undefined") {
  const { configure } = await import("@testing-library/dom");
  configure({ asyncUtilTimeout: 10_000 });
}
