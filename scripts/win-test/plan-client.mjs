// A small MCP client for trying AI plans against the running Catamaran (an AI client's file
// operations are shown as a plan before they run). It starts catamaran-mcp over stdio, as an AI
// client would, lists a folder, proposes "sort these files into folders by year" with
// plan_propose and then reports plan_status until the user applied or dropped the plan.
//
// It changes no file itself: applying is the user's Enter in Catamaran.
//
//   node scripts/win-test/plan-client.mjs <catamaran-mcp.exe> <folder> [seconds to wait, default 120]

import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const [exe, folder, waitArg] = process.argv.slice(2);
if (!exe || !folder) {
  console.error("usage: node plan-client.mjs <catamaran-mcp.exe> <folder> [seconds]");
  process.exit(2);
}
const waitSeconds = Number(waitArg ?? 120);

const server = spawn(exe, ["--root", folder], { stdio: ["pipe", "pipe", "inherit"] });
const pending = new Map();
let nextId = 1;
createInterface({ input: server.stdout }).on("line", (line) => {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }
  const waiter = pending.get(msg.id);
  if (!waiter) return;
  pending.delete(msg.id);
  if (msg.error) waiter.reject(new Error(msg.error.message));
  else waiter.resolve(msg.result);
});

function request(method, params) {
  const id = nextId++;
  server.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
  return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
}

async function tool(name, args = {}) {
  const r = await request("tools/call", { name, arguments: args });
  return { error: !!r.isError, body: r.structuredContent ?? {}, text: (r.content ?? []).map((c) => c.text).filter(Boolean).join(" ") };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

try {
  await request("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "plan test client", version: "1" } });
  server.stdin.write(JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }) + "\n");

  const listed = await tool("list_dir", { path: folder });
  if (listed.error) throw new Error(`list_dir: ${listed.body.message}`);
  const files = listed.body.entries.filter((e) => e.kind === "file");
  const base = listed.body.path ?? folder;
  const sep = base.includes("/") && !base.includes("\\") ? "/" : "\\";
  const at = (...parts) => [base.replace(/[\\/]$/, ""), ...parts].join(sep);
  const steps = files.map((e) => ({ op: "move", from: at(e.name), to: at(String(new Date(e.modified).getFullYear()), e.name) }));
  console.log(`listed ${files.length} file(s) in ${base}`);

  const proposed = await tool("plan_propose", { title: "Sort these files into folders by year", steps });
  console.log(`plan_propose: ${proposed.error ? "REFUSED" : "shown"}: ${proposed.error ? proposed.body.message : proposed.text}`);
  if (proposed.error) process.exitCode = 1;
  else {
    let last = "";
    for (let i = 0; i < waitSeconds; i++) {
      const status = await tool("plan_status");
      const line = JSON.stringify(status.body);
      if (line !== last) console.log(`plan_status: ${line}`);
      last = line;
      if (status.body.state !== "shown") break;
      await sleep(1000);
    }
  }
} catch (err) {
  console.error(String(err?.message ?? err));
  process.exitCode = 1;
} finally {
  server.stdin.end();
  server.kill();
}
