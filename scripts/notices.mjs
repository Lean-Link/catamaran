// Writes THIRD-PARTY-NOTICES.md: every Rust crate that is built into catamaran.exe and
// catamaran-mcp.exe, with its licence and the licence texts its package ships.
//
//   node scripts/notices.mjs            the crates of the Windows build (what is published now)
//   node scripts/notices.mjs --target x86_64-unknown-linux-gnu   another platform's crates
//   node scripts/notices.mjs --check    writes nothing; fails if the file isn't up to date
//
// Run it after changing a dependency (Cargo.toml or Cargo.lock). It needs the crates' sources,
// which cargo has downloaded once the project was built. Crates used only by tests are left out.
// It prints the licences it found, and names every crate whose licence needs a look.

import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "THIRD-PARTY-NOTICES.md");
const args = process.argv.slice(2);
const check = args.includes("--check");
const target = args.includes("--target") ? args[args.indexOf("--target") + 1] : "x86_64-pc-windows-msvc";

const meta = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", target, "--manifest-path", join(root, "src-tauri", "Cargo.toml")], {
    encoding: "utf8",
    maxBuffer: 1 << 28,
  }),
);

// From our own crates, along every dependency that isn't for tests only.
const packages = new Map(meta.packages.map((p) => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const ours = new Set(meta.workspace_members);
const seen = new Set(ours);
const queue = [...ours];
while (queue.length) {
  for (const dep of nodes.get(queue.pop()).deps) {
    if (seen.has(dep.pkg) || dep.dep_kinds.every((k) => k.kind === "dev")) continue;
    seen.add(dep.pkg);
    queue.push(dep.pkg);
  }
}
const crates = [...seen]
  .filter((id) => !ours.has(id))
  .map((id) => packages.get(id))
  .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

// The licence texts a package ships beside its Cargo.toml.
const LICENCE_FILE = /^(licen[sc]e|copying|copyright|notice|unlicense)/i;
const tidy = (text) => text.replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").trim();
function texts(pkg) {
  const dir = dirname(pkg.manifest_path);
  let names = [];
  try {
    names = readdirSync(dir, { withFileTypes: true }).filter((e) => e.isFile() && LICENCE_FILE.test(e.name)).map((e) => e.name);
  } catch {
    // No source folder: listed without a text.
  }
  return names.sort().map((name) => ({ name, text: tidy(readFileSync(join(dir, name), "utf8")) })).filter((t) => t.text);
}

// One text is printed once, however many crates ship it (the Apache licence is the same in all).
const byText = new Map();
const without = [];
for (const pkg of crates) {
  const found = texts(pkg);
  if (!found.length) without.push(pkg);
  for (const { name, text } of found) {
    if (!byText.has(text)) byText.set(text, []);
    byText.get(text).push({ pkg, name });
  }
}

const label = (pkg) => `${pkg.name} ${pkg.version}`;
const licence = (pkg) => pkg.license ?? (pkg.license_file ? `see ${pkg.license_file}` : "not stated");
const fence = (text) => "```text\n" + text.replace(/```/g, "'''") + "\n```";

const counts = new Map();
for (const pkg of crates) counts.set(licence(pkg), (counts.get(licence(pkg)) ?? 0) + 1);
const summary = [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));

const lines = [
  "# Third-party notices",
  "",
  "Catamaran is built with the open-source software listed here. Each part stays under its own",
  "licence; Catamaran's own licence is in `LICENSE-MIT` and `LICENSE-APACHE`.",
  "",
  "This file is made by `node scripts/notices.mjs` from the project's dependency list: don't edit it",
  `by hand. It covers the ${crates.length} Rust crates built into the programs for \`${target}\`.`,
  "",
  "## Shipped as files",
  "",
  "- **PDF.js** (Mozilla, Apache-2.0), with its JBIG2 and OpenJPEG decoders: `src/vendor/pdfjs/`,",
  "  where its `LICENSE` files are. It draws PDF pages in the review panel.",
  ...(target.includes("linux")
    ? [
        "- **GTK 3, WebKitGTK 4.1 and the libraries they need**: the .deb package uses the ones of your",
        "  system. The AppImage carries copies taken from Ubuntu 22.04, each under its own licence (most",
        "  under the LGPL); their sources are at https://packages.ubuntu.com. They are not part of this",
        "  source.",
      ]
    : target.includes("apple")
    ? [
        "- **WebKit**: the window is drawn by the WebKit that is part of macOS, under Apple's own terms.",
        "  Nothing of it is in the disk image, and it is not part of this source.",
      ]
    : [
        "- **Microsoft Edge WebView2**: the installer may download Microsoft's WebView2 runtime, which is",
        "  under Microsoft's own terms. It is not part of this source.",
      ]),
  "",
  "## Licences in use",
  "",
  "| Licence, as the crate states it | Crates |",
  "|---|---|",
  ...summary.map(([name, n]) => `| ${name} | ${n} |`),
  "",
  "## Crates",
  "",
  "| Crate | Licence | Source |",
  "|---|---|---|",
  ...crates.map((p) => `| ${label(p)} | ${licence(p)} | ${p.repository ?? p.homepage ?? `https://crates.io/crates/${p.name}`} |`),
  "",
];
if (without.length) {
  lines.push(
    "## Crates whose package holds no licence text",
    "",
    "Their licence is the one named in the table above, by the authors named here.",
    "",
    ...without.map((p) => `- ${label(p)}: ${licence(p)}${p.authors?.length ? `, by ${p.authors.join(", ")}` : ""}`),
    "",
  );
}
lines.push("## Licence texts", "", "Each text is followed by nothing else of its crate; the crates that ship it are named above it.", "");
const groups = [...byText].map(([text, users]) => ({ text, users })).sort((a, b) => b.users.length - a.users.length || label(a.users[0].pkg).localeCompare(label(b.users[0].pkg)));
for (const { text, users } of groups) {
  lines.push(`### ${users.length === 1 ? `${label(users[0].pkg)} (${users[0].name})` : `${users.length} crates`}`, "");
  if (users.length > 1) lines.push(users.map((u) => `${label(u.pkg)} (${u.name})`).join(", "), "");
  lines.push(fence(text), "");
}
const result = lines.join("\n");

// What needs a person's look: no licence stated, or a licence in it that isn't on this list
// (permissive ones, and MPL-2.0, which only asks that changes to its own files stay open).
const EASY = new Set(["MIT", "MIT-0", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "0BSD", "Unicode-3.0", "Unicode-DFS-2016", "CC0-1.0", "Unlicense", "BSL-1.0", "MPL-2.0", "bzip2-1.0.6", "Apache-2.0 WITH LLVM-exception"]);
const look = crates.filter((p) => !p.license || !p.license.split(/\s+(?:OR|AND)\s+|\s*\/\s*|[()]/i).filter(Boolean).every((id) => EASY.has(id.trim())));

console.log(`${crates.length} crates for ${target}; ${byText.size} different licence texts; ${without.length} crates without a text in their package.`);
for (const [name, n] of summary) console.log(`  ${String(n).padStart(4)}  ${name}`);
console.log(look.length ? `Look at the licence of: ${look.map((p) => `${label(p)} [${licence(p)}]`).join("; ")}` : "Every licence named is on the list of permissive ones (or MPL-2.0).");

if (check) {
  let current = "";
  try {
    current = tidy(readFileSync(out, "utf8"));
  } catch {
    // Missing counts as out of date.
  }
  if (current !== tidy(result)) {
    console.error("THIRD-PARTY-NOTICES.md is out of date: run node scripts/notices.mjs");
    process.exit(1);
  }
} else {
  writeFileSync(out, result);
  console.log(`Wrote ${out.slice(root.length + 1)} (${Math.round(result.length / 1024)} KB).`);
}
