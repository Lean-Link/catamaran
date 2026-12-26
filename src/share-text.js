// Phone link (Net > Share with Phone): the window's texts and small calculations.
// Pure; the dialog is sharedialog.js, the server is Rust (core/src/share.rs).

export const SHARE_DEFAULTS = { uploads: false, port: 0, maxUploadMb: 2048, idleMinutes: 30 };

const whole = (v, min, max, d) => (Number.isInteger(v) && v >= min && v <= max ? v : d);

/** The share's settings with anything odd put back to its default. */
export function cleanShare(raw) {
  const s = raw !== null && typeof raw === "object" ? raw : {};
  return {
    uploads: s.uploads === true,
    port: s.port === 0 ? 0 : whole(s.port, 1024, 65535, SHARE_DEFAULTS.port),
    maxUploadMb: whole(s.maxUploadMb, 1, 65536, SHARE_DEFAULTS.maxUploadMb),
    idleMinutes: whole(s.idleMinutes, 0, 1440, SHARE_DEFAULTS.idleMinutes),
  };
}

/** Why `path` can't be shared, or null. A drive is never shared, only a folder. */
export function folderProblem(path) {
  const p = String(path ?? "").trim();
  if (!p) return "Choose the folder to share";
  if (/^[a-z]:[\\/]*$/i.test(p) || /^[\\/]+$/.test(p)) return "Share a folder, not a whole drive";
  if (/^\\\\[^\\]+(\\[^\\]*)?\\?$/.test(p)) return "Share a folder, not a whole network share";
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(p)) return "Only a folder on this PC can be shared";
  return null;
}

/** The chip in the top bar: "" when nothing is shared. */
export function chipText(status) {
  if (!status?.on) return "";
  const n = status.devices ?? 0;
  return n === 0 ? "Phone: sharing" : n === 1 ? "Phone: 1 device" : `Phone: ${n} devices`;
}

export function chipTitle(status) {
  if (!status?.on) return "";
  return `Sharing ${status.folder} with phones on this network (${status.uploads ? "uploads allowed" : "read-only"}). Click to stop.`;
}

/** One line under the QR code. */
export function statusLine(status) {
  if (!status?.on) return "";
  const n = status.devices ?? 0;
  const who = n === 0 ? "No device connected yet" : n === 1 ? "1 device connected" : `${n} devices connected`;
  const moved = [];
  if (status.sent) moved.push(status.sent === 1 ? "1 file sent" : `${status.sent} files sent`);
  if (status.received) moved.push(status.received === 1 ? "1 file received" : `${status.received} files received`);
  return [who, ...moved].join(" · ");
}

/** How an address reads in the dialog's list. */
export function addressLabel(ip) {
  return ip === "127.0.0.1" ? "127.0.0.1 (this PC only: to try the page here first)" : ip;
}

/**
 * A QR code as one SVG path: `qr` is { size, rows } with rows of "1" (dark) and "0".
 * Returns { size, d }: `size` squares across including a quiet border of `quiet` squares.
 * Dark squares next to each other in a row become one rectangle. null for a broken code.
 */
export function qrPath(qr, quiet = 4) {
  const n = qr?.size;
  if (!Number.isInteger(n) || n < 21 || !Array.isArray(qr.rows) || qr.rows.length !== n) return null;
  if (!qr.rows.every((row) => typeof row === "string" && row.length === n && /^[01]+$/.test(row))) return null;
  let d = "";
  qr.rows.forEach((row, y) => {
    for (const run of row.matchAll(/1+/g)) d += `M${run.index + quiet} ${y + quiet}h${run[0].length}v1h-${run[0].length}z`;
  });
  return { size: n + 2 * quiet, d };
}
