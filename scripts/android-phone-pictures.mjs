// Pictures of each phone screen, for looking at the phone layout without a
// phone. Not a test: run by android-device-tests.sh in the emulator job, it
// never fails the job, and says in the log what it could not reach.
//
//   node scripts/android-phone-pictures.mjs <package> <output folder>
//
// It drives the app through the WebView's DevTools socket (debug builds open
// one) to press buttons by their words, uses the real Back key, and keeps each
// screen as a PNG in the output folder, also printed to the log as base64 on
// PHONE-SHOT lines, so the pictures can be read from the job's log as well as
// from its artifact.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [pkg, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const log = (...a) => console.log("phone pictures:", ...a);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const adb = (...a) => execFileSync("adb", a, { maxBuffer: 64 << 20 });
const sh = (...a) => adb("shell", ...a).toString().trim();

// The runner's emulator is 320x640 at 160 dpi, smaller than any phone in use.
// Draw it as a common phone instead (393 x 851 CSS pixels, at 2x so the log
// copies stay small), and put it back afterwards.
sh("wm", "size", "786x1702");
sh("wm", "density", "320");
sh("am", "force-stop", pkg);
// The first launch asks for Nearby devices, which would cover every picture.
try { sh("pm", "grant", pkg, "android.permission.BLUETOOTH_CONNECT"); } catch { /* older Android */ }
sh("logcat", "-c");
sh("am", "start", "-W", "-n", `${pkg}/.MainActivity`);

let ws;
let seq = 0;
const waiting = new Map();
function cdp(method, params = {}) {
  const id = ++seq;
  ws.send(JSON.stringify({ id, method, params }));
  return new Promise((resolve, reject) => {
    waiting.set(id, { resolve, reject });
    setTimeout(() => waiting.has(id) && (waiting.delete(id), reject(new Error(`${method} timed out`))), 20000);
  });
}

async function connect() {
  for (let i = 0; i < 60; i++) {
    const pid = (() => { try { return sh("pidof", pkg); } catch { return ""; } })();
    const sockets = sh("cat", "/proc/net/unix");
    const name = pid && sockets.match(new RegExp(`webview_devtools_remote_${pid}\\b`))?.[0];
    if (name) {
      adb("forward", "tcp:9333", `localabstract:${name}`);
      try {
        const pages = await (await fetch("http://127.0.0.1:9333/json/list")).json();
        const page = pages.find((p) => p.type === "page" && p.webSocketDebuggerUrl);
        if (page) {
          ws = new WebSocket(page.webSocketDebuggerUrl);
          await new Promise((ok, bad) => { ws.onopen = ok; ws.onerror = bad; });
          ws.onmessage = (m) => {
            const msg = JSON.parse(m.data);
            const w = waiting.get(msg.id);
            if (!w) return;
            waiting.delete(msg.id);
            msg.error ? w.reject(new Error(msg.error.message)) : w.resolve(msg.result);
          };
          return true;
        }
      } catch { /* not listening yet */ }
    }
    await sleep(1000);
  }
  log("no DevTools socket for the WebView");
  log(sh("cat", "/proc/net/unix").split("\n").filter((l) => l.includes("devtools")).join("\n") || "(none listed)");
  return false;
}

// userGesture: a press made here counts as the person's, as a real tap does.
// Without it the page's history entries are made without a gesture, Chromium
// skips them, and Back would leave the app where a real tap would not.
async function js(expression) {
  const r = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true, userGesture: true });
  return r.result?.value;
}

// The element to press: "css:<selector>", or the visible button-like element
// whose first line of text is exactly the words given, lowest on screen first
// (the bottom bar's "Codes" rather than a heading that says Codes).
const FIND = `(want) => {
  if (want.startsWith("css:")) {
    return [...document.querySelectorAll(want.slice(4))].find((e) => e.getBoundingClientRect().width > 0) || null;
  }
  const els = [...document.querySelectorAll("button, a, summary, [role=tab], [role=button], .menu-row")]
    .filter((e) => {
      const r = e.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && (e.innerText || "").trim().split("\\n")[0].trim() === want;
    });
  els.sort((a, b) => b.getBoundingClientRect().top - a.getBoundingClientRect().top);
  return els[0] || null;
}`;

async function waitFor(want, ms = 20000) {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    if (await js(`!!(${FIND})(${JSON.stringify(want)})`)) return true;
    await sleep(500);
  }
  log(`no "${want}" on screen`);
  return false;
}

async function tap(want, settle = 1500) {
  if (!(await waitFor(want))) return false;
  await js(`(${FIND})(${JSON.stringify(want)}).click()`);
  await sleep(settle);
  return true;
}

// The real Back key. It must close what is open inside the app, never the app.
async function back() {
  sh("input", "keyevent", "KEYCODE_BACK");
  await sleep(1500);
  const front = sh("dumpsys", "activity", "activities").split("\n").find((l) => l.includes("ResumedActivity")) ?? "";
  if (!front.includes(pkg)) throw new Error(`Back left the app; in front: ${front.trim()}`);
}

// The device's own screenshot. DevTools' screenshot is not used: on the
// emulator's GPU it hangs and then crashes the app.
async function shot(name) {
  try {
    const png = adb("exec-out", "screencap", "-p");
    writeFileSync(join(out, `${name}.png`), png);
    const chunks = png.toString("base64").match(/.{1,8000}/g);
    chunks.forEach((c, i) => console.log(`PHONE-SHOT ${name} ${i + 1}/${chunks.length} ${c}`));
    log(`took ${name}`);
  } catch (e) {
    log(`no picture of ${name}: ${e.message}`);
  }
}

async function run() {
  if (!(await connect())) return;
  if (!(await waitFor("Virtual vehicle", 60000))) return;
  await shot("01-connect");
  if (!(await tap("Virtual vehicle")) || !(await tap("Connect", 3000))) return;
  // Connecting reads the VIN and scans for modules before the screen settles.
  await waitFor("css:.appbar-module", 30000);
  await sleep(4000);
  await shot("02-check");
  if (await tap("css:.appbar-module")) { await shot("03-module-sheet"); await back(); }
  if (await tap("css:.appbar-conn")) { await shot("04-connection-sheet"); await back(); }
  if (await tap("Codes", 3000)) await shot("05-codes");
  if (await tap("Whole car")) await shot("06-whole-car");
  if (await tap("Live")) await shot("07-live");
  if (await tap("Start", 6000)) { await shot("08-live-running"); await tap("Stop"); }
  if (await tap("Guided tests")) await shot("09-guided-tests");
  if (await tap("Ask")) await shot("10-ask");
  if (await tap("More")) await shot("11-more");
  if (await tap("Sessions", 3000)) await shot("12-sessions");
  await back();
  await shot("13-back-to-more");
  if (await tap("App settings", 3000)) await shot("14-app-settings");
  await back();
  await back();
  await shot("15-back-to-check");
}

try {
  await run();
} catch (e) {
  log(`stopped: ${e.message}`);
  const lines = adb("logcat", "-d", "-v", "time").toString().split("\n");
  console.log(lines.filter((l) => /Tauri\/Console|FATAL|Fatal signal|Abort message|AndroidRuntime|wtfault/.test(l)).slice(-80).join("\n"));
} finally {
  try { ws?.close(); } catch { /* already closed */ }
  sh("wm", "size", "reset");
  sh("wm", "density", "reset");
}
