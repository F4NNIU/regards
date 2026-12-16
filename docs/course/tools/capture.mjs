#!/usr/bin/env node
// Pictures of the app for a course: screenshots of the desktop app's preview
// (its sample mail, no daemon), one per stop of the preview's tour.
//
//   cd apps/desktop && npm run dev          (the preview, on port 1420)
//   node docs/course/tools/capture.mjs OUTDIR stop[:theme[:x,y,w,h]] ...
//
// stop is a tour stop's id (apps/desktop/src/preview/stops.ts); theme is light
// or dark; x,y,w,h crops, in the window's own pixels (1440 by 900, drawn at
// 1.5x). The app is shown in English.
// Chrome is found in the usual places; set CHROME to its path otherwise, and
// PREVIEW_URL if the preview runs elsewhere. Needs Node 22 or later (WebSocket).
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [outDir, ...wanted] = process.argv.slice(2);
const BASE = process.env.PREVIEW_URL || "http://127.0.0.1:1420";
const PORT = 9333;
const chrome =
  process.env.CHROME ||
  [
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
    "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
  ].find((p) => existsSync(p));
if (!outDir || !chrome) {
  console.error(chrome ? "usage: capture.mjs OUTDIR stop[:theme[:x,y,w,h]] ..." : "Chrome not found: set CHROME to its path.");
  process.exit(2);
}
const prof = mkdtempSync(join(tmpdir(), "course-shots-"));
const proc = spawn(chrome, ["--headless=new", "--disable-gpu", `--remote-debugging-port=${PORT}`, `--user-data-dir=${prof}`, "--hide-scrollbars", "--no-first-run", "--lang=en-US", "--accept-lang=en-US", "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let info;
for (let i = 0; i < 50 && !info; i++) {
  try {
    info = await (await fetch(`http://127.0.0.1:${PORT}/json/version`)).json();
  } catch {
    await sleep(200);
  }
}
const ws = new WebSocket(info.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
let id = 0;
const waiting = new Map();
ws.addEventListener("message", (e) => {
  const m = JSON.parse(e.data);
  if (m.id && waiting.has(m.id)) {
    const { res, rej } = waiting.get(m.id);
    waiting.delete(m.id);
    m.error ? rej(new Error(JSON.stringify(m.error))) : res(m.result);
  }
});
const send = (method, params = {}, sessionId) =>
  new Promise((res, rej) => {
    const n = ++id;
    waiting.set(n, { res, rej });
    ws.send(JSON.stringify({ id: n, method, params, sessionId }));
  });

const { targetId } = await send("Target.createTarget", { url: "about:blank" });
const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
const s = (m, p) => send(m, p, sessionId);
await s("Page.enable");
await s("Runtime.enable");
await s("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1.5, mobile: false });
const evalJs = async (expr) => (await s("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true })).result.value;
// Runs fn in the page with args handed over as values, never pasted into code.
const callJs = async (fn, ...args) => {
  const { result: page } = await s("Runtime.evaluate", { expression: "globalThis" });
  const call = { objectId: page.objectId, functionDeclaration: fn.toString(), arguments: args.map((value) => ({ value })) };
  return (await s("Runtime.callFunctionOn", { ...call, awaitPromise: true, returnByValue: true })).result.value;
};

// The tour's stops, as the preview itself defines them.
await s("Page.navigate", { url: `${BASE}/preview.html` });
await sleep(4000);
const STOPS = JSON.parse(await evalJs(`import("/src/preview/stops.ts").then(m => JSON.stringify(m.STOPS))`));

for (const w of wanted) {
  const [stopId, theme, clipSpec] = w.split(":");
  const stop = STOPS.find((x) => x.id === stopId);
  if (!stop) {
    console.log("no such stop:", stopId);
    continue;
  }
  // As the tour's own links do (apps/desktop/src/preview/Tour.tsx).
  const params = { updates: "off", fresh: "1", ...(stop.params || {}) };
  if (params.layout || params.sidebar) delete params.fresh;
  params.theme = theme === "dark" ? "dark" : "light";
  const q = new URLSearchParams(params);
  if (stop.steps?.length) q.set("do", stop.steps.join("|"));
  const prefs = JSON.stringify({ language: "en", mailAppAsked: true, ...(stop.prefs || {}) });
  await callJs((value) => {
    localStorage.clear();
    localStorage.setItem("regards.prefs", value);
    return 1;
  }, prefs);
  await s("Page.navigate", { url: `${BASE}/preview.html?${q}` });
  await sleep((stop.steps || []).reduce((t, st) => t + (st.startsWith("wait:") ? +st.slice(5) : 150), 0) + 2500);
  await evalJs(`(() => { const st = document.createElement("style"); st.textContent = ".tour-launch, .tour { display: none !important }"; document.head.appendChild(st); return 1; })()`);
  await sleep(300);
  const clip = clipSpec ? (([x, y, width, height]) => ({ x, y, width, height, scale: 1 }))(clipSpec.split(",").map(Number)) : undefined;
  const { data } = await s("Page.captureScreenshot", { format: "png", ...(clip ? { clip, captureBeyondViewport: false } : {}) });
  const file = join(outDir, `${stopId}${theme === "dark" ? "-dark" : ""}.png`);
  writeFileSync(file, Buffer.from(data, "base64"));
  console.log("wrote", file, "-", stop.label);
}
ws.close();
proc.kill();
