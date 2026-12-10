#!/usr/bin/env node
// A course, laid out as the slide viewer lays it out, checked in headless Chrome.
//
//   node docs/course/tools/check.mjs                      every slide; exits 1 on a problem
//   node docs/course/tools/check.mjs cover ipc …           only these slides
//   node docs/course/tools/check.mjs --shot out.png a,b,c  a picture of those slides, half size, two per row
//   node docs/course/tools/check.mjs --pdf out.pdf         the whole course as a PDF, one slide a page
//
// "Regards, from zero" is checked by default; put --deck inside first for
// "Regards, inside", the course for contributors in docs/course/inside.
//
// It looks for text out of its box or off the slide, text on text, a line through
// text, text too small (reading text under 26px; diagram labels, code and table
// heads under 24px), a title on two lines, and slides that stop high (a warning).
// Chrome is found in the usual places; set CHROME to its path otherwise.
// Needs nothing installed: Node 18 or later and Chrome.
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const tools = dirname(fileURLToPath(import.meta.url));
const repo = resolve(tools, "..", "..", "..");
const args = process.argv.slice(2);
const deck = args[0] === "--deck" ? args.splice(0, 2)[1] : "";
const course = resolve(tools, "..", deck);
const fontDir = resolve(repo, "website", "assets", "fonts");
const font = (file) => pathToFileURL(join(fontDir, file)).href;
const d = JSON.parse(readFileSync(join(course, "deck.json"), "utf8"));
const css = readFileSync(join(course, "deck.css"), "utf8");
// Pictures are /_blob/<id> in the published deck; here they are images/<file> (images/images.json).
const imagesJson = join(course, "images", "images.json");
const blobs = existsSync(imagesJson) ? JSON.parse(readFileSync(imagesJson, "utf8")) : {};
const slides = d.order
  .map((id) => readFileSync(join(course, "slides", id + ".html"), "utf8"))
  .join("\n")
  .replace(/\/_blob\/([0-9a-f]+)/g, (m, b) => (blobs[b] ? pathToFileURL(join(course, "images", blobs[b])).href : m));

const html = `<!DOCTYPE html><html><head><meta charset="utf-8"><title>check</title>
<style>
@font-face{font-family:"Sora";font-weight:100 900;src:url("${font("sora-latin.woff2")}") format("woff2")}
@font-face{font-family:"Manrope";font-weight:200 800;src:url("${font("manrope-latin.woff2")}") format("woff2")}
@font-face{font-family:"JetBrains Mono";font-weight:100 800;src:url("${font("jetbrains-mono-latin.woff2")}") format("woff2")}
/* the viewer's own base (artifact-type/reference/viewer.md) */
* { margin: 0 }
body { font: 32px/1.2 sans-serif; counter-reset: page }
body > section { width: 1920px !important; height: 1080px !important; overflow: hidden !important; box-sizing: border-box !important; position: relative; isolation: isolate }
section[hidden], aside, noscript { display: none !important }
h1 { font-size: 96px; font-weight: 600 }
h2 { font-size: 64px; font-weight: 600 }
h3 { font-size: 44px; font-weight: 600 }
p, li, h1, h2, h3, td, th { overflow-wrap: break-word; text-wrap: pretty }
table { width: 100%; border-collapse: separate; border-spacing: 0; border: solid #0003; border-width: 2px 0 0 2px }
th, td { padding: .35em .6em; text-align: left; border: solid #0003; border-width: 0 2px 2px 0 }
x-shape, x-icon, x-embed { display: block }
x-connector { display: inline-block; border-color: transparent !important }
.fragment { opacity: 1 !important }
</style>
<style>
${css}
</style></head><body>
${slides}
<pre id="report">pending</pre>
<script>
(async () => {
  const ns = 'http://www.w3.org/2000/svg';
  const lines = []; // {sec, pts:[[x,y]...] in page coords}
  function draw(c, host, pts, heads) {
    const cs = getComputedStyle(c);
    const svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('style', 'position:absolute;left:0;top:0;overflow:visible;pointer-events:none');
    svg.setAttribute('width', '1'); svg.setAttribute('height', '1');
    const col = cs.color; const sw = parseFloat(cs.borderTopWidth) || 2;
    const pl = document.createElementNS(ns, 'polyline');
    pl.setAttribute('points', pts.map(p => p.join(',')).join(' '));
    pl.setAttribute('fill', 'none'); pl.setAttribute('stroke', col); pl.setAttribute('stroke-width', String(sw));
    pl.setAttribute('stroke-linecap', 'round'); pl.setAttribute('stroke-linejoin', 'round');
    if (cs.borderTopStyle === 'dashed') pl.setAttribute('stroke-dasharray', '10 8');
    svg.append(pl);
    const head = (a, b) => {
      const ang = Math.atan2(b[1] - a[1], b[0] - a[0]); const L = 4.5 * sw, W = 2.6 * sw;
      const tri = document.createElementNS(ns, 'polygon');
      tri.setAttribute('points', [[b[0], b[1]], [b[0] - L * Math.cos(ang) + W * Math.sin(ang), b[1] - L * Math.sin(ang) - W * Math.cos(ang)], [b[0] - L * Math.cos(ang) - W * Math.sin(ang), b[1] - L * Math.sin(ang) + W * Math.cos(ang)]].map(p => p.join(',')).join(' '));
      tri.setAttribute('fill', col); svg.append(tri);
    };
    if (heads.end) head(pts[pts.length - 2], pts[pts.length - 1]);
    if (heads.start) head(pts[1], pts[0]);
    host.appendChild(svg);
    const hr = host.getBoundingClientRect();
    lines.push({ el: c, pts: pts.map(([x, y]) => [x + hr.left, y + hr.top]) });
  }
  for (const c of [...document.querySelectorAll('x-connector')]) {
    const h = c.getAttribute('head') || 'end';
    const heads = { end: h === 'end' || h === 'both' || c.getAttribute('head-end') === 'filled', start: h === 'both' || c.getAttribute('head-start') === 'filled' };
    if (c.getAttribute('head-end') === 'none') heads.end = false;
    if (c.hasAttribute('x1')) {
      const host = c.parentElement;
      const x1 = +c.getAttribute('x1'), y1 = +c.getAttribute('y1'), x2 = +c.getAttribute('x2'), y2 = +c.getAttribute('y2'), rt = c.getAttribute('route');
      const pts = rt === 'hv' ? [[x1, y1], [x2, y1], [x2, y2]] : rt === 'vh' ? [[x1, y1], [x1, y2], [x2, y2]] : [[x1, y1], [x2, y2]];
      draw(c, host, pts, heads);
    } else {
      // a sized flow child: from one corner (tl default) to the opposite one
      const r = c.getBoundingClientRect(); const host = c.offsetParent || c.closest('section');
      const hr = host.getBoundingClientRect();
      const L = r.left - hr.left, T = r.top - hr.top, R = r.right - hr.left, B = r.bottom - hr.top;
      const from = c.getAttribute('from') || 'tl';
      const a = { tl: [L, T], tr: [R, T], bl: [L, B], br: [R, B] }[from];
      const b = { tl: [R, B], tr: [L, B], bl: [R, T], br: [L, T] }[from];
      draw(c, host, [a, b], heads);
    }
  }
  const sheet = location.hash.startsWith('#sheet:') ? location.hash.slice(7).split(',') : null;
  await document.fonts.ready;
  await new Promise(r => setTimeout(r, 300));

  const textRects = (root) => {
    // every non-blank text node under root (not in aside/svg), with its line boxes
    const res = [];
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let n;
    while ((n = w.nextNode())) {
      if (!n.textContent.trim()) continue;
      const el = n.parentElement;
      if (el.closest('aside') || el.closest('svg')) continue;
      const cs = getComputedStyle(el);
      if (cs.visibility === 'hidden' || cs.display === 'none' || +cs.opacity === 0) continue;
      const rg = document.createRange(); rg.selectNodeContents(n);
      for (const r of rg.getClientRects()) if (r.width > 0.5 && r.height > 0.5) res.push({ el, node: n, r });
    }
    return res;
  };
  const hit = (a, b, m = 1) => a.left < b.right - m && b.left < a.right - m && a.top < b.bottom - m && b.top < a.bottom - m;
  const segHitsRect = (p, q, r) => {
    // Liang-Barsky clip of segment p->q against rect shrunk by 3px
    const x0 = r.left + 3, x1 = r.right - 3, y0 = r.top + 3, y1 = r.bottom - 3;
    if (x1 <= x0 || y1 <= y0) return false;
    let t0 = 0, t1 = 1; const dx = q[0] - p[0], dy = q[1] - p[1];
    const P = [-dx, dx, -dy, dy], Q = [p[0] - x0, x1 - p[0], p[1] - y0, y1 - p[1]];
    for (let i = 0; i < 4; i++) {
      if (P[i] === 0) { if (Q[i] < 0) return false; }
      else { const t = Q[i] / P[i]; if (P[i] < 0) { if (t > t1) return false; if (t > t0) t0 = t; } else { if (t < t0) return false; if (t < t1) t1 = t; } }
    }
    return t0 <= t1;
  };
  const short = s => (s || '').replace(/\\s+/g, ' ').trim().slice(0, 38);
  const out = [];
  const secs = [...document.querySelectorAll('body > section')];
  const nonContent = /^(cover|closing|p\\d-title)$/;
  for (const s of secs) {
    const sr = s.getBoundingClientRect();
    const issues = [];
    const texts = textRects(s).filter(t => !t.el.closest('.mark-foot') && !t.el.classList.contains('eyebrow'));
    // 1. stays inside the content box (bottom 928 + 2, right 1792 + 2)
    let maxB = 0, maxR = 0, worst = null;
    for (const t of texts) { const b = t.r.bottom - sr.top, rr = t.r.right - sr.left; if (b > maxB) { maxB = b; worst = t; } if (rr > maxR) maxR = rr; }
    for (const el of s.querySelectorAll('.node, .card, .note, .code, .topic, img, x-embed, .host > *')) {
      if (el.closest('aside')) continue; const r = el.getBoundingClientRect(); if (!r.width && !r.height) continue;
      const b = r.bottom - sr.top, rr = r.right - sr.left; if (b > maxB) { maxB = b; worst = { el, node: el }; } if (rr > maxR) maxR = rr;
    }
    if (maxB > 930) issues.push('BOTTOM ' + Math.round(maxB) + ' (' + short(worst.node.textContent) + ')');
    if (maxR > 1794) issues.push('RIGHT ' + Math.round(maxR));
    // 2. text that leaves its box
    for (const box of s.querySelectorAll('.node, .card, .note, .code, .topic, .chip, td, th')) {
      const br = box.getBoundingClientRect(); const cs = getComputedStyle(box);
      const inner = { left: br.left + parseFloat(cs.borderLeftWidth), right: br.right - parseFloat(cs.borderRightWidth), top: br.top + parseFloat(cs.borderTopWidth), bottom: br.bottom - parseFloat(cs.borderBottomWidth) };
      for (const t of textRects(box)) {
        const o = Math.max(inner.left - t.r.left, t.r.right - inner.right, inner.top - t.r.top, t.r.bottom - inner.bottom);
        if (o > 1.5) { issues.push('OUT OF BOX +' + Math.round(o) + ' ' + (box.className || box.tagName) + ': ' + short(t.node.textContent)); break; }
      }
    }
    // 3. text on text (different elements, neither inside the other)
    const seen = new Set();
    for (let i = 0; i < texts.length; i++) for (let j = i + 1; j < texts.length; j++) {
      const a = texts[i], b = texts[j];
      if (a.node === b.node || a.el.contains(b.el) && a.el !== b.el && false) continue;
      if (a.node === b.node) continue;
      if (hit(a.r, b.r, 2)) {
        const key = a.node.textContent + '|' + b.node.textContent; if (seen.has(key)) continue; seen.add(key);
        issues.push('TEXT ON TEXT: ' + short(a.node.textContent) + ' / ' + short(b.node.textContent));
      }
    }
    // 4. a line through text
    for (const ln of lines.filter(l => s.contains(l.el))) {
      for (const t of texts) {
        for (let k = 0; k + 1 < ln.pts.length; k++) if (segHitsRect(ln.pts[k], ln.pts[k + 1], t.r)) { issues.push('LINE THROUGH TEXT: ' + short(t.node.textContent)); k = 99; }
      }
    }
    // 5. reading text under 26px; diagram labels, code and table heads under 24px (footer and page route excepted)
    const small = new Map();
    for (const t of texts) {
      if (t.el.closest('.route')) continue;
      const fs = parseFloat(getComputedStyle(t.el).fontSize);
      const min = t.el.closest(".node, .lbl, .code, th, .chip, .host, .mono, .tag, .files, kbd, code") ? 24 : 26;
      if (fs < min) { const k = fs + 'px'; if (!small.has(k)) small.set(k, short(t.node.textContent)); }
    }
    for (const [k, v] of small) issues.push('SMALL ' + k + ': ' + v);
    // 6. title on one line; content reaches down the slide
    const h2 = s.querySelector('h2');
    const h2lines = h2 ? Math.round(h2.getBoundingClientRect().height / parseFloat(getComputedStyle(h2).lineHeight)) : 0;
    if (h2lines > 1) issues.push('TITLE ' + h2lines + ' LINES');
    if (!nonContent.test(s.id) && maxB < 720) issues.push('EMPTY BELOW ' + Math.round(maxB));
    out.push(s.id.padEnd(16) + ' bottom ' + String(Math.round(maxB)).padStart(4) + (issues.length ? '\\n    ' + issues.join('\\n    ') : ''));
  }
  if (sheet) {
    document.body.style.cssText = 'margin:0;display:flex;flex-wrap:wrap;width:1920px;background:#888';
    for (const s of secs) { if (!sheet.includes(s.id)) s.style.display = 'none'; else s.style.zoom = '0.5'; }
    // keep the asked order
    for (const id of sheet) { const s = document.getElementById(id); if (s) document.body.appendChild(s); }
    document.getElementById('report').style.display = 'none';
  }
  document.getElementById('report').textContent = out.join('\\n');
})();
</script></body></html>`;

const chrome =
  process.env.CHROME ||
  [
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
    "C:/Program Files (x86)/Google/Chrome/Application/chrome.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ].find((p) => existsSync(p));
if (!chrome) {
  console.error("Chrome not found: set CHROME to its path.");
  process.exit(2);
}
const dir = mkdtempSync(join(tmpdir(), "course-check-"));
const file = join(dir, "check.html");
writeFileSync(file, html);
const flags = ["--headless=new", "--disable-gpu", "--allow-file-access-from-files", "--hide-scrollbars", "--user-data-dir=" + join(dir, "profile"), "--virtual-time-budget=20000"];
try {
  if (args[0] === "--pdf") {
    // One slide a page, 1920 by 1080: every step shown, no motion, no report.
    const print = "<style>@page{size:1920px 1080px;margin:0}html,body{margin:0;padding:0;background:#fff}body>section{break-after:page;break-inside:avoid;margin:0!important}#report{display:none!important}*{animation:none!important;transition:none!important}</style>";
    writeFileSync(file, html.replace("</head>", print + "</head>"));
    execFileSync(chrome, [...flags, "--no-pdf-header-footer", "--print-to-pdf=" + resolve(args[1]), pathToFileURL(file).href], { stdio: "ignore" });
    console.log("wrote", resolve(args[1]));
  } else if (args[0] === "--shot") {
    const [, out, ids] = args;
    const n = ids.split(",").filter(Boolean).length;
    execFileSync(chrome, [...flags, "--window-size=1920," + Math.ceil(n / 2) * 540, "--screenshot=" + resolve(out), pathToFileURL(file).href + "#sheet:" + ids], { stdio: "ignore" });
    console.log("wrote", resolve(out));
  } else {
    const dom = execFileSync(chrome, [...flags, "--dump-dom", pathToFileURL(file).href], { maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "ignore"] }).toString();
    const m = dom.match(/<pre id="report"[^>]*>([\s\S]*?)<\/pre>/);
    if (!m) throw new Error("the page gave no report");
    const text = m[1].replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, "\"").replace(/&#39;/g, "'").replace(/&amp;/g, "&");
    let blocks = text.split(/\n(?=\S)/);
    if (args.length) blocks = blocks.filter((b) => args.includes(b.split(/\s/)[0]));
    console.log(blocks.join("\n"));
    const problems = blocks.filter((b) => b.split("\n").slice(1).some((l) => !l.trim().startsWith("EMPTY BELOW")));
    console.log(`-- ${blocks.length} slides, ${problems.length} with problems`);
    process.exitCode = problems.length ? 1 : 0;
  }
} finally {
  // Chrome may hold its profile for a moment after it exits.
  rmSync(dir, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}
