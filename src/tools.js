// Files menu tools: Change Attributes (dialog) and Compare By Content (side-by-side viewer).

import { el, openModal, closeModal, withTree } from "./dialog.js";
import { ENCODINGS, MAX_PARTS, parseCount, partCount, partName } from "./encoding.js";
import { parseSize, PART_SIZES } from "./units.js";

const pad2 = (n) => String(n).padStart(2, "0");
/** A date for <input type="datetime-local"> (local time, seconds included). */
function localInput(ms) {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`;
}

const ATTRS = [
  ["readonly", "Read-only", "r"],
  ["archive", "Archive", "a"],
  ["hidden", "Hidden", "h"],
  ["system", "System", "s"],
];

/**
 * Files > Change Attributes. `items`: the marked items (or the cursor item) with readonly /
 * archive / hidden / system / modified / isDir. Each attribute is a check box; when the items
 * differ it starts in the third, "leave as it is" state and a click cycles on → off → leave.
 * Resolves with { readonly, archive, hidden, system: true | false | null, modified, created,
 * recursive } for set_attributes, or null when cancelled or nothing changes.
 */
export function changeAttributesDialog({ items, title }) {
  return new Promise((resolve) => {
    const anyDir = items.some((it) => it.isDir);
    const boxes = ATTRS.map(([key, label, letter]) => {
      const on = items.filter((it) => it[key]).length;
      const mixed = on > 0 && on < items.length;
      const box = el("input", { type: "checkbox", checked: on === items.length });
      box.indeterminate = mixed;
      // Three states only where the items differ (or for folder contents, see below).
      const state = { key, box, start: mixed ? null : on === items.length, value: mixed ? null : on === items.length, mixed };
      box.addEventListener("click", () => {
        if (state.mixed || recursive.checked) {
          // leave → on → off → leave
          state.value = state.value === null ? true : state.value === true ? false : null;
          box.checked = state.value === true;
          box.indeterminate = state.value === null;
        } else {
          state.value = box.checked;
        }
      });
      return { state, row: el("label", { className: "attr-row" }, box, ` ${label} `, el("small", { textContent: `(${letter})` })) };
    });

    const first = items.find((it) => it.modified != null);
    const dateOn = el("input", { type: "checkbox" });
    const when = el("input", { type: "datetime-local", step: 1, value: localInput(first?.modified ?? Date.now()), disabled: true });
    const now = el("button", { type: "button", textContent: "Now", disabled: true });
    const createdToo = el("input", { type: "checkbox", disabled: true });
    dateOn.addEventListener("change", () => {
      when.disabled = now.disabled = createdToo.disabled = !dateOn.checked;
      if (dateOn.checked) when.focus();
    });
    now.addEventListener("click", () => { when.value = localInput(Date.now()); });

    const recursive = el("input", { type: "checkbox", disabled: !anyDir });
    recursive.addEventListener("change", () => {
      // Inside folders the files differ, so every box gets the "leave as it is" state too.
      for (const { state } of boxes) {
        if (recursive.checked && state.value === state.start) {
          state.value = null;
          state.box.checked = false;
          state.box.indeterminate = true;
        } else if (!recursive.checked && state.value === null && !state.mixed) {
          state.value = state.start;
          state.box.checked = state.start;
          state.box.indeterminate = false;
        }
      }
    });

    const ok = el("button", { type: "button", className: "primary", textContent: "OK" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const dlg = el("dialog", { className: "modal attrs" },
      el("h2", { textContent: "Change attributes" }),
      el("p", { raw: true, className: "attrs-what", textContent: title }),
      el("fieldset", { className: "opt-group" }, el("legend", { textContent: "Attributes" }),
        el("div", { className: "attr-grid" }, ...boxes.map((b) => b.row)),
        el("small", { className: "attrs-hint", textContent: "A box with a dash leaves that attribute as it is on each item." })),
      el("fieldset", { className: "opt-group" }, el("legend", { textContent: "Date and time" }),
        el("label", { className: "attr-row" }, dateOn, " Change the modification date to:"),
        el("div", { className: "find-row" }, when, now),
        el("label", { className: "attr-row" }, createdToo, " Also set the creation date")),
      el("label", { className: "attr-row" }, recursive, " Include everything inside the folders"),
      el("div", { className: "buttons" }, ok, cancel));

    const finish = (value) => {
      closeModal(dlg);
      resolve(value);
    };
    ok.addEventListener("click", () => {
      const change = { recursive: recursive.checked };
      let any = false;
      for (const { state } of boxes) {
        const changed = state.value !== null && (recursive.checked || state.mixed || state.value !== state.start);
        change[state.key] = changed ? state.value : null;
        any ||= changed;
      }
      if (dateOn.checked) {
        const ms = new Date(when.value).getTime();
        if (Number.isNaN(ms)) {
          when.focus();
          return;
        }
        change.modified = ms;
        if (createdToo.checked) change.created = ms;
        any = true;
      }
      finish(any ? change : null);
    });
    cancel.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    openModal(dlg);
    ok.focus();
  });
}

/**
 * Files > Compare By Content, and the Compare button of the "file already exists" question:
 * shows how two files differ. `result` comes from the compare_files command.
 */
export function showComparison({ left, right, result, formatSize }) {
  return new Promise((resolve) => {
    const head = el("div", { className: "cmp-head" },
      el("div", {}, el("strong", { textContent: "Left: " }), left, el("small", { textContent: `  ${formatSize(result.leftSize)}` })),
      el("div", {}, el("strong", { textContent: "Right: " }), right, el("small", { textContent: `  ${formatSize(result.rightSize)}` })));
    let verdict;
    if (result.identical) verdict = "The files are identical.";
    else if (!result.text) {
      verdict = `The files differ, first at byte ${result.firstDifference?.toLocaleString() ?? "?"}`
        + (result.leftSize !== result.rightSize ? " (the sizes differ too)." : ".")
        + (result.leftSize > 8 * 1024 * 1024 || result.rightSize > 8 * 1024 * 1024
          ? " Files over 8 MB are compared byte by byte only." : " They aren't text, so there's no line-by-line view.");
    } else {
      verdict = `${result.changes} difference${result.changes === 1 ? "" : "s"}.`
        + (result.truncated ? " Only the first 20,000 lines are shown." : "");
    }
    const status = el("p", { className: "find-status", textContent: verdict });

    const body = el("tbody");
    const starts = []; // row index where each changed block starts
    if (result.text && !result.identical) {
      let prev = "same";
      result.rows.forEach((r, i) => {
        if (r.kind !== "same" && prev === "same") starts.push(i);
        prev = r.kind;
        body.append(el("tr", { className: `cmp-${r.kind}` },
          el("td", { className: "ln", textContent: r.leftLine ?? "" }),
          el("td", { className: "tx", textContent: r.left ?? "" }),
          el("td", { className: "ln", textContent: r.rightLine ?? "" }),
          el("td", { className: "tx", textContent: r.right ?? "" })));
      });
    }
    const wrap = el("div", { className: "cmp-wrap", tabIndex: 0 },
      el("table", { className: "cmp-table" },
        el("colgroup", {}, el("col", { className: "ln" }), el("col"), el("col", { className: "ln" }), el("col")),
        body));
    let at = -1;
    const go = (dir) => {
      if (!starts.length) return;
      at = Math.min(Math.max(at + dir, 0), starts.length - 1);
      body.querySelector(".current")?.classList.remove("current");
      const row = body.children[starts[at]];
      row.classList.add("current");
      row.scrollIntoView({ block: "center" });
      status.textContent = `${verdict} Difference ${at + 1} of ${starts.length}.`;
    };
    const next = el("button", { type: "button", className: "primary", textContent: "Next difference", disabled: !starts.length, title: "Next difference (F8 or Alt+Down)" });
    const prevBtn = el("button", { type: "button", textContent: "Previous difference", disabled: !starts.length, title: "Previous difference (Shift+F8 or Alt+Up)" });
    const close = el("button", { type: "button", textContent: "Close" });
    next.addEventListener("click", () => go(1));
    prevBtn.addEventListener("click", () => go(-1));

    const dlg = el("dialog", { className: "modal compare" },
      el("h2", { textContent: "Compare by content" }),
      head, status,
      result.text && !result.identical ? wrap : null,
      el("div", { className: "buttons" }, prevBtn, next, close));
    const finish = () => {
      closeModal(dlg);
      resolve();
    };
    close.addEventListener("click", finish);
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish();
    });
    dlg.addEventListener("keydown", (e) => {
      if ((e.key === "F8" && !e.shiftKey) || (e.altKey && e.key === "ArrowDown")) { e.preventDefault(); go(1); }
      else if ((e.key === "F8" && e.shiftKey) || (e.altKey && e.key === "ArrowUp")) { e.preventDefault(); go(-1); }
    });
    openModal(dlg);
    if (starts.length) go(1);
    (starts.length ? next : close).focus();
  });
}

/** Checksum kinds for Files > Create Checksum File(s): [algo for Rust, label, file extension]. */
export const SUM_KINDS = [
  ["crc32", "CRC32 (.sfv)", "sfv"],
  ["md5", "MD5", "md5"],
  ["sha1", "SHA-1", "sha1"],
  ["sha256", "SHA-256", "sha256"],
  ["sha512", "SHA-512", "sha512"],
];
/** Extensions Verify Checksums reads (`.sha` is SHA-1 from older tools). */
export const SUM_EXTS = new Set(["sfv", "md5", "sha", "sha1", "sha256", "sha512"]);

/**
 * Files > Create Checksum File(s). `head`: what is being hashed (a node); `dir` + `base`: the
 * suggested file is `dir\base.<ext>`; `canEach`: only files are chosen, so one checksum file per
 * file is possible. Resolves with { algo, into } (into: the path typed, or null for one file per
 * file), or null when cancelled.
 */
export function checksumDialog({ head, dir, base, algo, canEach, joinPath }) {
  return new Promise((resolve) => {
    let ext = (SUM_KINDS.find(([a]) => a === algo) ?? SUM_KINDS[3])[2];
    const field = el("input", { type: "text", spellcheck: false, autocomplete: "off", value: joinPath(dir, `${base}.${ext}`) });
    const radios = SUM_KINDS.map(([value, label, e]) => {
      const r = el("input", { type: "radio", name: "sum-kind", value, checked: e === ext });
      r.addEventListener("change", () => {
        // Swap the extension of the suggested name when it still ends in the old one.
        const v = field.value;
        if (v.toLowerCase().endsWith(`.${ext}`)) field.value = `${v.slice(0, -ext.length)}${e}`;
        ext = e;
        eachHint.textContent = `(name.ext.${e}, next to it)`;
      });
      return el("label", { className: "attr-row" }, r, ` ${label}`);
    });
    const each = el("input", { type: "checkbox", disabled: !canEach });
    const eachHint = el("small", { textContent: `(name.ext.${ext}, next to it)` });
    each.addEventListener("change", () => { field.disabled = each.checked; });
    const ok = el("button", { type: "submit", className: "primary", textContent: "OK" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const form = el("form", { method: "dialog" },
      el("h2", { textContent: "Create checksum file" }),
      head,
      el("fieldset", { className: "opt-group" }, el("legend", { textContent: "Kind" }), el("div", { className: "attr-grid" }, ...radios)),
      el("label", { className: "field-label", textContent: "Write the checksums to:" }),
      field,
      el("label", { className: "attr-row", title: canEach ? "" : "Only for files, not folders" }, each, " One checksum file for each file ", eachHint),
      el("div", { className: "buttons" }, ok, cancel));
    const dlg = el("dialog", { className: "modal wide sums" }, form);
    const finish = (value) => {
      closeModal(dlg);
      resolve(value);
    };
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const chosen = radios.map((r) => r.querySelector("input")).find((r) => r.checked).value;
      const into = field.value.trim().replace(/^"(.*)"$/, "$1");
      if (!each.checked && !into) return field.focus();
      finish({ algo: chosen, into: each.checked ? null : into });
    });
    cancel.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    openModal(dlg);
    field.focus();
    const name = field.value.length - base.length - ext.length - 1;
    field.setSelectionRange(name, name + base.length);
  });
}

/** Verify Checksums' result: counts, then each file that isn't OK, then the OK ones. */
export function showVerification({ v, title }) {
  const counts = [
    `${v.ok} OK`,
    v.bad && `${v.bad} different`,
    v.missing && `${v.missing} missing`,
    v.errors && `${v.errors} couldn't be read`,
    v.unreadable && `${v.unreadable} line(s) that aren't checksums`,
  ].filter(Boolean).join(", ");
  const LABEL = { ok: "OK", bad: "DIFFERENT", missing: "MISSING", error: "ERROR" };
  const table = el("table", { className: "sum-result" },
    ...v.rows.map((r) => el("tr", { className: r.state },
      el("td", { textContent: LABEL[r.state] }),
      el("td", { textContent: r.name }),
      el("td", { textContent: r.state === "error" ? r.note : "" }))));
  const ok = el("button", { type: "button", className: "primary", textContent: "OK" });
  const allGood = !v.bad && !v.missing && !v.errors && !v.cancelled;
  const dlg = el("dialog", { className: "modal wide sums sum-check" },
    el("h2", { textContent: title }),
    el("p", { className: allGood ? "" : "sum-problem", textContent: `${v.cancelled ? "Cancelled. " : ""}${counts}.${allGood ? " Every file matches." : ""}` }),
    el("div", { className: "sum-scroll" }, table),
    el("div", { className: "buttons" }, ok));
  return new Promise((resolve) => {
    const finish = () => {
      closeModal(dlg);
      resolve();
    };
    ok.addEventListener("click", finish);
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish();
    });
    openModal(dlg);
    ok.focus();
  });
}

/**
 * Files > Encode File. `head`: what is encoded (a node); `dest`: the suggested folder;
 * `format`, `lines`, `bytes`: the last ones chosen; `files`: [{ name, size }] (for the hint).
 * Resolves with { format, dest, lines, bytes, limit } or null when cancelled.
 */
export function encodeDialog({ head, dest, format, lines, bytes, files, pickFolder }) {
  return new Promise((resolve) => {
    const field = el("input", { type: "text", spellcheck: false, autocomplete: "off", value: dest });
    const hint = el("small", { className: "attrs-hint" });
    const count = (value, title) => el("input", { type: "text", spellcheck: false, autocomplete: "off", value, title, placeholder: "all" });
    const linesField = count(lines, "Empty: everything in one file");
    const bytesField = count(bytes, "Empty: everything in one file");
    const chosen = () => radios.map((l) => l.querySelector("input")).find((r) => r.checked).value;
    /** What the two fields ask for, or null when they can't be used. */
    const limit = () => {
      const l = { lines: parseCount(linesField.value), bytes: parseCount(bytesField.value) };
      return Number.isNaN(l.lines) || Number.isNaN(l.bytes) ? null : l;
    };
    const show = () => {
      const l = limit();
      const kind = chosen();
      const counts = l ? files.map((f) => partCount(f.size, kind, l)) : [];
      const total = counts.reduce((a, b) => a + b, 0);
      const problem = !l ? "Type whole numbers, or leave the fields empty."
        : counts.includes(0) ? "Too small: a file needs room for one line."
          : counts.some((n) => n > MAX_PARTS) ? `That makes more than ${MAX_PARTS} parts of a file; choose larger ones.` : "";
      ok.disabled = !!problem;
      const name = files.length === 1 ? files[0].name : "name.ext";
      const parts = Math.max(...counts);
      hint.textContent = problem || (files.length > 1
        ? `Writes ${partName(name, kind, 1, 1)} for each file${total > files.length ? `, in parts (${partName(name, kind, 1, 2)}, …) when it is longer: ${total} files in all` : ""}`
        : parts > 1 ? `Writes ${partName(name, kind, 1, parts)} … ${partName(name, kind, parts, parts)} (${parts} files)` : `Writes ${partName(name, kind, 1, 1)}`);
    };
    const radios = ENCODINGS.map(([value, label]) => {
      const r = el("input", { type: "radio", name: "encoding", value, checked: value === format });
      r.addEventListener("change", show);
      return el("label", { className: "attr-row" }, r, ` ${label}`);
    });
    const start = ENCODINGS.findIndex(([v]) => v === format);
    radios[Math.max(start, 0)].querySelector("input").checked = true;
    for (const f of [linesField, bytesField]) f.addEventListener("input", show);
    const ok = el("button", { type: "submit", className: "primary", textContent: "Encode" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const grid = el("div", { className: "attr-grid" }, ...radios);
    grid.style.gridTemplateColumns = `repeat(${radios.length}, 1fr)`; // the three on one row
    const form = el("form", { method: "dialog" },
      el("h2", { textContent: "Encode file" }),
      head,
      el("label", { className: "field-label", textContent: "Write to the folder:" }),
      withTree(field, pickFolder),
      el("fieldset", { className: "opt-group" }, el("legend", { textContent: "Encoding" }), grid),
      el("div", { className: "enc-limits" },
        el("label", {}, "Lines per file:", linesField), el("label", {}, "Bytes per file:", bytesField),
        el("small", { className: "attrs-hint", textContent: "(without the headers)" })),
      hint,
      el("div", { className: "buttons" }, ok, cancel));
    const dlg = el("dialog", { className: "modal wide sums" }, form);
    const finish = (value) => {
      closeModal(dlg);
      resolve(value);
    };
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const folder = field.value.trim().replace(/^"(.*)"$/, "$1");
      if (!folder) return field.focus();
      if (ok.disabled) return linesField.focus();
      finish({ format: chosen(), dest: folder, lines: linesField.value.trim(), bytes: bytesField.value.trim(), limit: limit() });
    });
    cancel.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    show();
    openModal(dlg);
    field.focus();
    field.select();
  });
}

/**
 * Files > Decode File. `head`: what is decoded (a node); `dest`: the suggested folder;
 * `autoRename`: the box's last state. Resolves with { dest, autoRename } or null when cancelled.
 */
export function decodeDialog({ head, dest, autoRename, pickFolder }) {
  return new Promise((resolve) => {
    const field = el("input", { type: "text", spellcheck: false, autocomplete: "off", value: dest });
    const box = el("input", { type: "checkbox", checked: autoRename });
    const ok = el("button", { type: "submit", className: "primary", textContent: "Decode" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const form = el("form", { method: "dialog" },
      el("h2", { textContent: "Decode file" }),
      head,
      el("label", { className: "field-label", textContent: "Write to the folder:" }),
      withTree(field, pickFolder),
      el("label", { className: "attr-row" }, box, " Auto-rename decoded files"),
      el("small", { className: "attrs-hint", textContent: 'When a name is taken, write "name (2).ext" instead of asking.' }),
      el("div", { className: "buttons" }, ok, cancel));
    const dlg = el("dialog", { className: "modal wide sums" }, form);
    const finish = (value) => {
      closeModal(dlg);
      resolve(value);
    };
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const folder = field.value.trim().replace(/^"(.*)"$/, "$1");
      if (!folder) return field.focus();
      finish({ dest: folder, autoRename: box.checked });
    });
    cancel.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    openModal(dlg);
    field.focus();
    field.select();
  });
}

/**
 * Files > Split File. `head`: what is split (a node); `size`: the file's size in bytes; `dest`:
 * the suggested folder for the parts; `partSize`: the last size typed. Resolves with
 * { dest, partSize } or null when cancelled.
 */
export function splitDialog({ head, size, dest, partSize, formatSize, pickFolder }) {
  return new Promise((resolve) => {
    const field = el("input", { type: "text", spellcheck: false, autocomplete: "off", value: dest });
    const listId = "part-sizes";
    const sizeField = el("input", { type: "text", spellcheck: false, autocomplete: "off", value: partSize });
    sizeField.setAttribute("list", listId);
    const presets = el("datalist", { id: listId }, ...PART_SIZES.map((v) => el("option", { value: v })));
    const count = el("small", { className: "attrs-hint" });
    const update = () => {
      const n = parseSize(sizeField.value);
      count.textContent = n == null
        ? "Type a size such as 100 MB, 1.5 GB or 250000 (bytes)."
        : n >= size
          ? `The file (${formatSize(size)}) fits in one part of that size.`
          : `${Math.ceil(size / n).toLocaleString()} parts of ${formatSize(n)} (the last one smaller), plus a .crc file to check them when combining.`;
      ok.disabled = n == null || n >= size;
    };
    const ok = el("button", { type: "submit", className: "primary", textContent: "Split" });
    const cancel = el("button", { type: "button", textContent: "Cancel" });
    const form = el("form", { method: "dialog" },
      el("h2", { textContent: "Split file" }),
      head,
      el("label", { className: "field-label", textContent: "Write the parts to the folder:" }),
      withTree(field, pickFolder),
      el("label", { className: "field-label", textContent: "Part size:" }),
      sizeField, presets, count,
      el("div", { className: "buttons" }, ok, cancel));
    const dlg = el("dialog", { className: "modal wide sums" }, form);
    const finish = (value) => {
      closeModal(dlg);
      resolve(value);
    };
    sizeField.addEventListener("input", update);
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const n = parseSize(sizeField.value);
      const folder = field.value.trim().replace(/^"(.*)"$/, "$1");
      if (n == null || n >= size) return sizeField.focus();
      if (!folder) return field.focus();
      finish({ dest: folder, partSize: n, typed: sizeField.value.trim() });
    });
    cancel.addEventListener("click", () => finish(null));
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      finish(null);
    });
    update();
    openModal(dlg);
    sizeField.focus();
    sizeField.select();
  });
}
