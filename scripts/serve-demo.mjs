// Serves ./src on http://localhost:1420 so the UI can be styled in a browser with demo data.
// No dependencies. Usage: npm run demo
// DEMO_CSP=1 (or the argument --csp) sends the desktop app's content security policy
// (tauri.conf.json) with every file, to see in a browser what that policy blocks.
// PORT=1421 (or --port=1421) picks another port.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../src/", import.meta.url));
const arg = (name) => process.argv.find((a) => a === name || a.startsWith(`${name}=`));
const port = Number(arg("--port")?.split("=")[1] ?? process.env.PORT) || 1420;
const csp = process.env.DEMO_CSP || arg("--csp")
  ? JSON.parse(await readFile(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp
  : null;
const types = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".png": "image/png",
  ".svg": "image/svg+xml",
};

createServer(async (req, res) => {
  const urlPath = decodeURIComponent(new URL(req.url, "http://x").pathname);
  const file = normalize(join(root, urlPath === "/" ? "index.html" : urlPath));
  if (!file.startsWith(root.endsWith(sep) ? root : root + sep)) {
    res.writeHead(403).end();
    return;
  }
  try {
    const body = await readFile(file);
    const head = { "content-type": types[extname(file)] ?? "application/octet-stream", "cache-control": "no-store" };
    if (csp) head["content-security-policy"] = csp;
    res.writeHead(200, head);
    res.end(body);
  } catch {
    res.writeHead(404).end("not found");
  }
}).listen(port, "127.0.0.1", () => console.log(`Demo UI on http://localhost:${port}`));
