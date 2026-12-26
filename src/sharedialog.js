// Net > Share with Phone: one folder for a phone's browser on the same network.
// Before Start: the folder, the upload tick and the two warnings. While it is on: the QR
// code, the address, who is connected, Stop. Closing the dialog leaves the share on (the chip
// in the top bar shows it and stops it). The rules are in docs/phone-link-design.md.

import { el, openModal, closeModal } from "./dialog.js";
import { addressLabel, folderProblem, qrPath, statusLine } from "./share-text.js";

const SVG = "http://www.w3.org/2000/svg";

/** The QR code as an SVG picture: dark squares on white, whatever the theme (phones need the contrast). */
function qrPicture(qr) {
  const shape = qrPath(qr);
  if (!shape) return el("p", { className: "share-warn", textContent: "The QR code can't be drawn. Type the address into the phone's browser instead." });
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", `0 0 ${shape.size} ${shape.size}`);
  svg.setAttribute("class", "share-qr");
  svg.setAttribute("role", "img");
  svg.setAttribute("aria-label", "QR code of the address");
  svg.setAttribute("shape-rendering", "crispEdges");
  const back = document.createElementNS(SVG, "rect");
  back.setAttribute("width", shape.size);
  back.setAttribute("height", shape.size);
  back.setAttribute("fill", "#ffffff");
  const squares = document.createElementNS(SVG, "path");
  squares.setAttribute("d", shape.d);
  squares.setAttribute("fill", "#000000");
  svg.append(back, squares);
  return svg;
}

/**
 * Opens the dialog.
 * - call: the backend
 * - status: the running share ({ on, url, folder, uploads, devices, qr… }) or null
 * - folder: the folder to offer (the active panel's), "" when that is no folder on a disk
 * - options: settings.share
 * - pickFolder(typed): the folder tree; resolves to a path or null
 * - onChange(status): the share started, changed or stopped (null)
 */
export function openShare({ call, status, folder, options, pickFolder, onChange }) {
  const body = el("div", { className: "share-body" });
  const buttons = el("div", { className: "buttons" });
  const dlg = el("dialog", { className: "modal share" }, el("h2", { textContent: "Share with Phone" }), body, buttons);
  let timer = null;

  const close = () => {
    clearInterval(timer);
    closeModal(dlg);
  };

  function button(label, run, kind = "") {
    const b = el("button", { type: "button", textContent: label, className: kind });
    b.addEventListener("click", run);
    return b;
  }

  async function setup() {
    clearInterval(timer);
    const path = el("input", { type: "text", value: folder, spellcheck: false, autocomplete: "off" });
    const browse = button("Browse…", async () => {
      const picked = await pickFolder(path.value);
      if (picked) path.value = picked;
      path.focus();
    });
    const uploads = el("input", { type: "checkbox", checked: options.uploads === true });
    const address = el("select");
    let addresses = [];
    try {
      addresses = await call("share_addresses");
    } catch {
      // The list stays empty: Start then says why.
    }
    address.replaceChildren(...addresses.map((ip) => el("option", { raw: true, value: ip, textContent: addressLabel(ip) })));
    const problem = el("p", { className: "share-warn" });
    const start = button("Start", async () => {
      const bad = folderProblem(path.value);
      if (bad) {
        problem.textContent = bad;
        return path.focus();
      }
      start.disabled = true;
      try {
        const started = await call("share_start", {
          path: path.value.trim(), uploads: uploads.checked, address: address.value || null,
          port: options.port, maxMb: options.maxUploadMb, idleMinutes: options.idleMinutes,
        });
        onChange(started);
        running(started);
      } catch (e) {
        start.disabled = false;
        problem.textContent = String(e?.message ?? e);
      }
    }, "primary");
    body.replaceChildren(
      el("p", { textContent: "The phone needs only its browser and the same Wi-Fi as this PC: it scans a QR code, sees this one folder and downloads files from it. No cable, no cloud, no account." }),
      el("label", { className: "share-field" }, el("span", { textContent: "Folder" }), el("div", { className: "share-row" }, path, browse)),
      ...(addresses.length > 1 ? [el("label", { className: "share-field" }, el("span", { textContent: "This PC's address" }), address)] : []),
      el("label", { className: "share-tick" }, uploads, el("span", { textContent: "The phone may upload files into this folder (nothing is ever overwritten)" })),
      el("p", { className: "share-note", textContent: "Plain HTTP: anyone on the same network who can read its traffic can see the files you transfer and the address. Use it on a network you trust (your home Wi-Fi), not in a café or hotel." }),
      el("p", { className: "share-note", textContent: "The first time, Windows Firewall asks whether Catamaran may accept connections. Allow it for private networks only; Catamaran changes no firewall rule itself." }),
      el("p", { className: "share-note", textContent: "Sharing stops when you stop it, when Catamaran closes, or after a while without any request (Options > Phone Link)." }),
      problem);
    buttons.replaceChildren(start, button("Cancel", close));
    path.focus();
    path.select();
  }

  function running(first) {
    const line = el("p", { raw: true, className: "share-status", textContent: statusLine(first) });
    const url = el("input", { type: "text", readOnly: true, className: "share-url", value: first.url, spellcheck: false });
    const copied = el("span", { className: "share-copied" });
    const copy = button("Copy", async () => {
      try {
        await navigator.clipboard.writeText(url.value);
        copied.textContent = "Copied";
      } catch {
        url.select();
        copied.textContent = "Press Ctrl+C";
      }
    });
    body.replaceChildren(
      el("div", { className: "share-on" },
        qrPicture(first.qr),
        el("div", { className: "share-side" },
          el("p", { textContent: "Scan this with the phone's camera, or type the address into its browser:" }),
          el("div", { className: "share-row" }, url, copy),
          copied,
          el("p", { raw: true, className: "share-folder", textContent: first.folder }),
          el("p", { textContent: first.uploads ? "The phone can download from this folder and upload into it." : "Read-only: the phone can download, not upload." }),
          line)),
      el("p", { className: "share-note", textContent: "Whoever has this address can reach the folder while the share is on: show the code only to your own devices. You can close this window; the chip in the top bar shows the share and stops it with a click." }));
    const stop = button("Stop Sharing", async () => {
      try {
        await call("share_stop");
      } catch {
        // It is gone either way.
      }
      onChange(null);
      setup();
    });
    buttons.replaceChildren(stop, button("Close", close, "primary"));
    buttons.lastChild.focus();
    clearInterval(timer);
    timer = setInterval(async () => {
      try {
        const now = await call("share_status", { qr: false });
        if (!now.on) {
          onChange(null, now.ended);
          return setup();
        }
        line.textContent = statusLine(now);
        onChange(now);
      } catch {
        // Try again at the next tick.
      }
    }, 2000);
  }

  dlg.addEventListener("cancel", (e) => {
    e.preventDefault();
    close();
  });
  dlg.addEventListener("keydown", (e) => {
    e.stopPropagation(); // the file list gets none of these keys
    if (/^F\d+$/.test(e.key)) e.preventDefault();
    else if (e.key === "Enter" && (e.target.tagName === "SELECT" || (e.target.tagName === "INPUT" && !e.target.readOnly))) {
      e.preventDefault();
      buttons.querySelector(".primary")?.click();
    }
  });

  openModal(dlg);
  if (status?.on) running(status);
  else setup();
}
