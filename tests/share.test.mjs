import test from "node:test";
import assert from "node:assert/strict";
import { SHARE_DEFAULTS, addressLabel, chipText, chipTitle, cleanShare, folderProblem, qrPath, statusLine } from "../src/share-text.js";

test("share settings: odd values go back to the defaults, uploads are off unless true", () => {
  assert.deepEqual(cleanShare(undefined), SHARE_DEFAULTS);
  assert.deepEqual(cleanShare({ uploads: "yes", port: 80, maxUploadMb: 0, idleMinutes: -1 }), SHARE_DEFAULTS);
  assert.deepEqual(cleanShare({ uploads: true, port: 8080, maxUploadMb: 100, idleMinutes: 0 }), { uploads: true, port: 8080, maxUploadMb: 100, idleMinutes: 0 });
  assert.deepEqual(cleanShare({ port: 70000, maxUploadMb: 1.5, idleMinutes: 5000 }), SHARE_DEFAULTS);
  assert.equal(SHARE_DEFAULTS.uploads, false, "read-only by default");
});

test("a drive or a whole network share is never shared", () => {
  for (const path of ["", "  ", "C:\\", "c:", "D:/", "/", "\\", "\\\\server\\share", "\\\\server\\share\\", "\\\\server", "ftp://host/dir"]) {
    assert.equal(typeof folderProblem(path), "string", path);
  }
  for (const path of ["C:\\Users\\me\\Pictures", "D:\\x", "\\\\server\\share\\folder", "/home/me/Pictures"]) {
    assert.equal(folderProblem(path), null, path);
  }
});

test("the chip says how many devices are connected", () => {
  assert.equal(chipText(null), "");
  assert.equal(chipText({ on: false }), "");
  assert.equal(chipText({ on: true, devices: 0 }), "Phone: sharing");
  assert.equal(chipText({ on: true, devices: 1 }), "Phone: 1 device");
  assert.equal(chipText({ on: true, devices: 3 }), "Phone: 3 devices");
  assert.match(chipTitle({ on: true, folder: "C:\\Pics", uploads: false }), /C:\\Pics.*read-only.*Click to stop/);
  assert.match(chipTitle({ on: true, folder: "C:\\Pics", uploads: true }), /uploads allowed/);
  assert.equal(chipTitle({ on: false }), "");
});

test("the status line counts devices and files", () => {
  assert.equal(statusLine({ on: false }), "");
  assert.equal(statusLine({ on: true, devices: 0, sent: 0, received: 0 }), "No device connected yet");
  assert.equal(statusLine({ on: true, devices: 2, sent: 1, received: 3 }), "2 devices connected · 1 file sent · 3 files received");
});

test("loopback is labelled as this PC only", () => {
  assert.match(addressLabel("127.0.0.1"), /this PC only/);
  assert.equal(addressLabel("192.168.1.20"), "192.168.1.20");
});

test("a QR code becomes one path, runs of dark squares merged, with a quiet border", () => {
  const rows = Array.from({ length: 21 }, () => "0".repeat(21));
  rows[0] = "1110" + "0".repeat(16) + "1";
  rows[2] = "0".repeat(20) + "1";
  const out = qrPath({ size: 21, rows });
  assert.equal(out.size, 29);
  assert.equal(out.d, "M4 4h3v1h-3zM24 4h1v1h-1zM24 6h1v1h-1z");
  assert.equal(qrPath({ size: 21, rows }, 0).d, "M0 0h3v1h-3zM20 0h1v1h-1zM20 2h1v1h-1z");
});

test("a broken QR code draws nothing", () => {
  const rows = Array.from({ length: 21 }, () => "0".repeat(21));
  assert.equal(qrPath(null), null);
  assert.equal(qrPath({ size: 21, rows: rows.slice(1) }), null);
  assert.equal(qrPath({ size: 21, rows: [...rows.slice(1), "0".repeat(20) + "x"] }), null);
  assert.equal(qrPath({ size: 21, rows: [...rows.slice(1), "<svg onload=alert(1)>"] }), null);
  assert.equal(qrPath({ size: 5, rows: ["00000", "00000", "00000", "00000", "00000"] }), null);
});
