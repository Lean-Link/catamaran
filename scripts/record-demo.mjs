// Records the pictures of the README from the browser demo (made-up files, nothing on disk is
// touched): the frames of docs/images/demo.gif and docs/images/screenshot.png.
//
//   node scripts/record-demo.mjs            writes the frames to docs/images/frames/ (ignored by git)
//   python scripts/demo-gif.py              puts them together (needs Pillow)
//
// It starts the demo server on its own port and a headless Edge or Chrome, and drives the page
// with real key presses over the browser's debugging port. BROWSER=<path> names another browser.
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const WIDTH = 960, HEIGHT = 600;
const PORT = 1427, DEBUG_PORT = 9347;
const root = fileURLToPath(new URL("..", import.meta.url));
const out = join(root, "docs", "images", "frames");

const browser = [
  process.env.BROWSER,
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "/usr/bin/chromium", "/usr/bin/google-chrome",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
].find((p) => p && existsSync(p));
if (!browser) throw new Error("No Edge or Chrome found: set BROWSER to one");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const profile = await mkdtemp(join(tmpdir(), "catamaran-demo-"));
const server = spawn(process.execPath, [join(root, "scripts", "serve-demo.mjs"), `--port=${PORT}`], { stdio: "ignore" });
const page = spawn(browser, [
  "--headless=new", `--remote-debugging-port=${DEBUG_PORT}`, `--user-data-dir=${profile}`, "--no-first-run",
  "--disable-extensions", "--hide-scrollbars", "--force-device-scale-factor=1", `--window-size=${WIDTH},${HEIGHT}`, "about:blank",
], { stdio: "ignore" });

async function finish() {
  page.kill();
  server.kill();
  await sleep(500);
  await rm(profile, { recursive: true, force: true }).catch(() => {});
}

try {
  let target;
  for (let i = 0; i < 50 && !target; i++) {
    await sleep(200);
    target = await fetch(`http://127.0.0.1:${DEBUG_PORT}/json/list`).then((r) => r.json()).then((l) => l.find((t) => t.type === "page")).catch(() => null);
  }
  if (!target) throw new Error("The browser's debugging port didn't answer");

  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, fail) => { socket.onopen = ok; socket.onerror = fail; });
  const waiting = new Map();
  let nextId = 0;
  socket.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (!waiting.has(m.id)) return;
    const { ok, fail } = waiting.get(m.id);
    waiting.delete(m.id);
    m.error ? fail(new Error(m.error.message)) : ok(m.result);
  };
  const send = (method, params = {}) => new Promise((ok, fail) => {
    waiting.set(++nextId, { ok, fail });
    socket.send(JSON.stringify({ id: nextId, method, params }));
  });
  const evaluate = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;

  const KEYS = { Tab: 9, Enter: 13, Escape: 27, " ": 32, ArrowUp: 38, ArrowDown: 40, Home: 36, End: 35 };
  /** press("Ctrl+Shift+P"), press("Tab"), press("ArrowDown", 3) */
  async function press(combo, times = 1) {
    const parts = combo.split("+");
    const key = parts.pop();
    const modifiers = (parts.includes("Alt") ? 1 : 0) | (parts.includes("Ctrl") ? 2 : 0) | (parts.includes("Shift") ? 8 : 0);
    const code = KEYS[key] ?? key.toUpperCase().charCodeAt(0);
    const event = {
      key: key.length === 1 && !parts.includes("Shift") ? key.toLowerCase() : key,
      code: key === " " ? "Space" : key.length === 1 ? `Key${key.toUpperCase()}` : key,
      windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, modifiers,
    };
    for (let i = 0; i < times; i++) {
      await send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...event });
      // A focused button is pressed by the character, not by the key going down.
      const text = modifiers ? null : key === " " ? " " : key === "Enter" ? "\r" : null;
      if (text) await send("Input.dispatchKeyEvent", { type: "char", text, ...event });
      await send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
      await sleep(120);
    }
  }
  const type = (text) => send("Input.insertText", { text });

  await mkdir(out, { recursive: true });
  let shot = 0;
  /** Saves what the page shows now. The name's number keeps the frames in order. */
  async function frame(name) {
    await sleep(350);
    const { data } = await send("Page.captureScreenshot", { format: "png" });
    const file = `${String(++shot).padStart(2, "0")}-${name}.png`;
    await writeFile(join(out, file), Buffer.from(data, "base64"));
    console.log(file);
  }

  await send("Emulation.setDeviceMetricsOverride", { width: WIDTH, height: HEIGHT, deviceScaleFactor: 1, mobile: false });
  await send("Page.navigate", { url: `http://localhost:${PORT}/?demo` });
  await sleep(2500);

  const only = process.argv[2];
  if (only === "--look") {
    // For working on this script: one picture of the start, and what the page says about itself.
    await frame("look");
    console.log(await evaluate("document.title + ' | ' + document.activeElement?.className"));
  } else {
    await story({ press, type, frame, evaluate, sleep });
  }
  socket.close();
} finally {
  await finish();
}

/**
 * What the pictures show: an assistant's plan arrives, one step is left out, the rest is
 * applied, and the whole thing is undone.
 */
async function story({ press, type, frame, evaluate, sleep }) {
  const dialogOpen = () => evaluate("!!document.querySelector('dialog[open]')");
  /** Waits until the page shows no dialog (an operation's progress, a question). */
  async function noDialog() {
    for (let i = 0; i < 100 && (await dialogOpen()); i++) await sleep(200);
    await sleep(400);
  }

  await press("Tab"); // the right panel: a folder of photos
  await frame("start");

  // The demo's stand-in for an AI client sending a plan (in the app it comes from catamaran-mcp).
  await press("Ctrl+Shift+P");
  await type("example ai plan");
  await sleep(400);
  await press("Enter");
  await sleep(600);
  await frame("plan");

  await press("Tab"); // into the plan
  await press("End"); // its last step: a file to the Recycle Bin
  await frame("plan-last-step");
  await press(" "); // leave that step out
  await frame("step-left-out");

  await press("Enter"); // apply the rest
  await sleep(300);
  await frame("applying");
  await noDialog();
  await frame("applied");

  await press("Ctrl+Shift+Z"); // undo the last operation
  await sleep(600);
  if (await dialogOpen()) {
    await frame("undo-asked");
    await press("Enter");
  }
  await noDialog();
  await frame("undone");
}
