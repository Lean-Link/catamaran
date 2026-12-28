// Builds the installer: catamaran.exe with catamaran-mcp.exe beside it, the two licence files and
// the third-party notices. On Linux: the packages, with `catamaran` and `catamaran-mcp`. On
// macOS: a disk image (.dmg) with Catamaran.app, which holds the same.
//
//   node scripts/installer.mjs            Windows: the NSIS setup program (installs for one user,
//                                         no admin). Linux: a .deb package and an AppImage.
//                                         macOS: a .dmg for the Mac it is built on.
//   node scripts/installer.mjs nsis msi   the kinds named (Tauri's bundle names)
//
// The result is in src-tauri/target/release/bundle/. The MCP program is built first and handed to
// Tauri as an "external binary" (src-tauri/tauri.bundle.conf.json), which is why this isn't plain
// `tauri build`: Tauri wants that file to exist before the app is compiled. Everyday builds
// (`npm run dev`, `cargo test`) don't use that config and don't need the file.
// Set CARGO_BUILD_JOBS to limit how many compilers run at once.

import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const tauriDir = join(root, "src-tauri");
const kinds = process.argv.slice(2);
const run = (program, args, cwd) => execFileSync(program, args, { cwd, stdio: "inherit" });

const host = execFileSync("rustc", ["-vV"], { encoding: "utf8" }).match(/^host: (.+)$/m)[1].trim();
const exe = process.platform === "win32" ? ".exe" : "";

// Dependencies changed since the notices were made? Then the installer would ship stale ones.
// The file in the repository lists the crates of the Windows build. Another system's build is
// made of other crates: there the file is written anew for that system, for this build only.
run(process.execPath, [join(root, "scripts", "notices.mjs"), ...(process.platform === "win32" ? ["--check"] : ["--target", host])], root);

console.log(`\n== catamaran-mcp (${host})`);
run("cargo", ["build", "--release", "-p", "catamaran-mcp"], tauriDir);
mkdirSync(join(tauriDir, "binaries"), { recursive: true });
copyFileSync(join(tauriDir, "target", "release", `catamaran-mcp${exe}`), join(tauriDir, "binaries", `catamaran-mcp-${host}${exe}`));

console.log("\n== catamaran and the installer");
const cli = join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
if (!existsSync(cli)) {
  console.error("The Tauri command line isn't installed here: run npm install first.");
  process.exit(1);
}
const usual = { win32: ["nsis"], darwin: ["dmg"] }[process.platform] ?? ["deb", "appimage"];
run(process.execPath, [cli, "build", "--config", "tauri.bundle.conf.json", "--bundles", ...(kinds.length ? kinds : usual)], tauriDir);

console.log("\n== made");
const bundle = join(tauriDir, "target", "release", "bundle");
for (const kind of readdirSync(bundle)) {
  for (const name of readdirSync(join(bundle, kind))) {
    const file = join(bundle, kind, name);
    if (statSync(file).isFile()) console.log(`${(statSync(file).size / 1048576).toFixed(1).padStart(7)} MB  ${file.slice(root.length + 1)}`);
  }
}
