// FTP without a window: how folders on a server are written as panel paths, addresses, and the
// saved connections. The dialogs and commands are in ftpui.js, the client in Rust (ftp.rs).
//
// A folder on a server is `::ftp\<connection>\dir\sub` in the panel, so everything that joins and
// splits panel paths works on it; the user sees `ftp://<connection>/dir/sub`, `sftp://…` when the
// connection is one over SSH (SFTP), or `s3://…` when it is an S3 store, whose buckets are the
// folders at the top. All three kinds are "FTP connections" in the code.

// Folders that a file system plugin shows (plugins.js) are written the same way, with `@` before
// the plugin's name; the user sees `\\\name\dir`.

import { PLACE } from "./plugins.js";

const PREFIX = "::ftp\\";

export const isFtp = (path) => (path ?? "").startsWith(PREFIX);

/** `{ name, dir }` of a panel path; dir as the server writes it, `/pub/sub`. */
export function ftpParts(path) {
  const [name, ...dirs] = path.slice(PREFIX.length).split("\\").filter(Boolean);
  return { name: name ?? "", dir: `/${dirs.join("/")}` };
}

export const ftpPath = (name, dir = "/") => [PREFIX + name, ...dir.split("/").filter(Boolean)].join("\\");

/** The folder above, or null for the top. */
export function ftpParent(path) {
  const { name, dir } = ftpParts(path);
  return dir === "/" ? null : ftpPath(name, dir.slice(0, dir.lastIndexOf("/")) || "/");
}

/** "sftp", "s3", or else "ftp". */
export const protocolNamed = (protocol) => (protocol === "sftp" || protocol === "s3" ? protocol : "ftp");

/** Connections that aren't FTP, by name in lower case: what `ftpShown` writes before `://`. */
const others = new Map();

/** Tells `ftpShown` which protocol the connection `name` speaks. */
export function noteProtocol(name, protocol) {
  if (protocolNamed(protocol) === "ftp") others.delete(String(name).toLowerCase());
  else others.set(String(name).toLowerCase(), protocol);
}

/** "sftp", "s3" or "ftp": what the connection `name` speaks. */
export const protocolOf = (name) => others.get(String(name).toLowerCase()) ?? "ftp";

/** As the header, the prompt and dialogs show it. */
export function ftpShown(path) {
  const { name, dir } = ftpParts(path);
  return name.startsWith(PLACE) ? `\\\\\\${name.slice(1)}${dir.replaceAll("/", "\\")}` : `${protocolOf(name)}://${name}${dir}`;
}

/** What was typed in a dialog, as a panel path, if it is a folder of a connection in `names`. */
export function ftpTyped(text, names) {
  const plugin = /^\\{3}([^/\\]+)([/\\].*)?$/.exec(text.trim());
  if (plugin) return ftpTyped(`ftp://${PLACE}${plugin[1]}${plugin[2] ?? ""}`, names);
  const m = /^(?:s?ftp|s3):\/\/([^/\\]+)([/\\].*)?$/i.exec(text.trim());
  const name = m && names.find((n) => n.toLowerCase() === m[1].toLowerCase());
  return name ? ftpPath(name, (m[2] ?? "/").replace(/\\/g, "/")) : isFtp(text) ? text : null;
}

const decode = (s) => {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
};

/** The port a protocol has when none is named. */
export const defaultPort = (protocol) => (protocol === "sftp" ? 22 : protocol === "s3" ? 443 : 21);

/**
 * `[ftp://][user[:password]@]host[:port][/dir]` as { protocol, host, port, user, password, dir,
 * tls }, or null when it is none. `ftpes://` (and `ftps://`) ask for encryption; `sftp://` is
 * SFTP and `s3://` an S3 store (then the user is the access key and the folder begins with the
 * bucket), and so is an address without `…://` when `protocol` says so.
 */
export function parseAddress(text, protocol = "ftp") {
  const m = /^(?:(ftp|ftps|ftpes|sftp|s3):\/\/)?(?:([^@/]*)@)?(\[[0-9a-f:.]+\]|[^:/@\s[\]]+)(?::(\d{1,5}))?(\/.*)?$/i.exec((text ?? "").trim());
  if (!m) return null;
  const scheme = (m[1] ?? "").toLowerCase();
  const speaks = protocolNamed(scheme || protocol);
  const port = m[4] ? Number(m[4]) : defaultPort(speaks);
  if (port < 1 || port > 65535) return null;
  const at = (m[2] ?? "").indexOf(":");
  const [user, password] = at < 0 ? [m[2] ?? "", ""] : [m[2].slice(0, at), m[2].slice(at + 1)];
  return { protocol: speaks, host: m[3].replace(/^\[|\]$/g, ""), port, user: decode(user), password: decode(password), dir: decode(m[5] ?? ""), tls: /^ftpe?s$/.test(scheme) };
}

/** A name that can stand in a panel path. */
export const cleanName = (name) => String(name ?? "").replace(/[\\/:*?"<>|]+|^\s*@+/g, " ").replace(/\s+/g, " ").trim().slice(0, 60);

export function freeName(name, taken) {
  const has = (n) => taken.some((t) => t.toLowerCase() === n.toLowerCase());
  if (!has(name)) return name;
  for (let i = 2; ; i++) if (!has(`${name} (${i})`)) return `${name} (${i})`;
}

/** Usable connections from whatever settings.toml holds. Never a password. */
export function cleanConnections(list) {
  const out = [];
  for (const c of Array.isArray(list) ? list : []) {
    const at = parseAddress(typeof c?.host === "string" ? c.host : "", c?.protocol);
    const name = cleanName(c?.name) || at?.host;
    if (!at || !name) continue;
    const text = (v) => (typeof v === "string" ? v : "");
    const [sftp, s3] = [at.protocol === "sftp", at.protocol === "s3"];
    out.push({
      name: freeName(name, out.map((o) => o.name)),
      protocol: at.protocol,
      host: at.host,
      port: Number.isInteger(c.port) && c.port > 0 && c.port < 65536 ? c.port : at.port,
      user: text(c.user),
      remoteDir: text(c.remoteDir),
      localDir: text(c.localDir),
      // A store is spoken to over HTTPS unless the connection says otherwise.
      tls: s3 ? c.tls !== false : !sftp && c.tls === true,
      passive: c.passive !== false,
      trusted: text(c.trusted),
      savedPassword: c.savedPassword === true,
      keyFile: sftp ? text(c.keyFile).trim() : "",
      region: s3 ? text(c.region).trim() : "",
    });
  }
  for (const c of out) noteProtocol(c.name, c.protocol);
  return out;
}

/** `user@host`, with the port when it isn't the protocol's own: for lists. */
export function whereShown(c) {
  const sftp = c.protocol === "sftp";
  const port = c.port === defaultPort(c.protocol) ? "" : `:${c.port}`;
  if (c.protocol === "s3") return `s3://${c.host}${port}`; // the access key says nothing to a reader
  return `${sftp ? "sftp://" : ""}${c.user ? `${c.user}@` : sftp ? "" : "anonymous@"}${c.host}${c.port === defaultPort(c.protocol) ? "" : `:${c.port}`}`;
}

const within = (n, low, high, d) => (Number.isFinite(n) ? Math.min(high, Math.max(low, Math.round(n))) : d);

/** What the client in Rust gets: a connection, its password (if typed) and Options > FTP. */
export function serverFor(c, o, password = "") {
  const from = within(o.portFrom, 1024, 65535, 10000);
  return {
    protocol: protocolNamed(c.protocol), keyFile: c.keyFile ?? "", region: c.region ?? "",
    host: c.host, port: c.port, user: c.user, password, tls: c.tls, trusted: c.trusted || null,
    passive: c.passive && o.passive !== false,
    portFrom: from, portTo: Math.max(from, within(o.portTo, 1024, 65535, 11000)), external: o.external ?? "",
    compress: o.compress === true && !isNearby(c.host), hidden: o.hidden === true,
    text: o.mode === "text" ? ["*"] : o.mode === "auto" ? extensions(o.textFiles) : [],
    retries: within(o.retries, 1, 1000, 10), delay: within(o.delay, 0, 3600, 5), stall: within(o.stall, 5, 3600, 30),
    log: o.log ? o.logFile ?? "" : null, // "": the default file
  };
}

/** What is wrong with a new master password for the saved logins, or "". */
export function masterProblem(first, second) {
  return first.length < 8 ? "Use at least 8 characters: this password is all that protects the saved logins" : first !== second ? "The two aren't the same" : "";
}

/** The extensions in `*.txt; *.htm css`. */
export const extensions = (text) => (text ?? "").split(/[;,\s]+/).map((m) => m.replace(/^\*?\./, "").toLowerCase()).filter((m) => /^[^*?.]+$/.test(m));

/** In the local network, where compressing costs more time than it saves. */
export function isNearby(host) {
  return !host.includes(".") && !host.includes(":") || /^(127|10|192\.168|169\.254|172\.(1[6-9]|2\d|3[01]))\./.test(host) || /^(::1$|fe80:|f[cd])/i.test(host);
}

/**
 * The lines of a download list: one address a line, `ftp://[user@]host/path/file` (or `sftp://`, `s3://`), after which
 * ` -> C:\folder` may name another target. `#` and `;` begin comments. Returns { items, bad }.
 */
export function parseDownloadList(text) {
  const items = [];
  const bad = [];
  for (const raw of String(text ?? "").split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || /^[#;]/.test(line)) continue;
    const [address, target] = line.split(/\s+->\s+/);
    const at = /^(ftp(e?s)?|sftp|s3):\/\//i.test(address) ? parseAddress(address) : null;
    if (!at || !at.dir || at.dir === "/") bad.push(line);
    else items.push({ ...at, path: at.dir.replace(/\/+$/, ""), isDir: at.dir.endsWith("/"), target: target ?? "" });
  }
  return { items, bad };
}
