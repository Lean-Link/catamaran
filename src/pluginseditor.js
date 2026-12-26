// Options > Plugins: the switch and the list of the plugins the user added. Edits go to
// draft.plugins, so Cancel drops them; looking at a file needs the switch to be on already.

import { ask, el } from "./dialog.js";
import { KINDS, cleanPlugins, entryFor, typedExtensions } from "./plugins.js";

/** app (set by main.js): { call, isOn(), errText } */
let app = null;
export const setPluginHost = (a) => (app = a);

export function pluginsEditor({ draft, markDirty }) {
  draft.plugins = cleanPlugins(draft.plugins);
  const { list } = draft.plugins;
  let sel = list.length ? 0 : -1;
  let sums = null; // the files' checksums now, once they are read

  const on = el("input", { type: "checkbox", checked: draft.plugins.on });
  on.addEventListener("change", () => {
    draft.plugins.on = on.checked;
    markDirty();
    draw();
  });
  const body = el("tbody");
  const problem = el("p", { className: "pack-problem", role: "alert" });
  const button = (textContent, title, run) => {
    const b = el("button", { type: "button", textContent, title });
    b.addEventListener("click", async () => {
      problem.textContent = "";
      try {
        await run();
      } catch (err) {
        problem.textContent = app.errText(err);
      }
    });
    return b;
  };

  const add = button("Add…", "Choose a plugin's file: .wcx64, .wdx64, .wfx64 or .wlx64", async () => {
    const path = await app.call("pick_file", { title: "Add a plugin" });
    if (!path) return;
    if (list.some((p) => p.path.toLowerCase() === path.toLowerCase())) throw new Error("This plugin is in the list already");
    const ok = await ask({
      title: "Add this plugin?", message: "A plugin is a program: it can do everything that you can do on this PC. Catamaran can't check whether it is safe. Add it only if you trust where it comes from.",
      detail: [path], wide: true, buttons: [{ label: "Load and add it", value: true, kind: "danger" }, { label: "Cancel", value: null }],
    });
    if (!ok) return;
    list.push(entryFor(path, await app.call("plugin_inspect", { path }), list.map((p) => p.name)));
    sel = list.length - 1;
    if (sums) sums[sel] = list[sel].sha256;
    markDirty();
    draw();
    if (list[sel].kind === "wcx") body.querySelector(".sel input")?.focus();
  });
  const configure = button("Configure…", "The plugin's own settings", () => app.call("plugin_settings", { path: list[sel].path }));
  const accept = button("It's fine", "Use the file as it is now", async () => {
    const p = list[sel];
    const ok = await ask({
      title: "The plugin's file has changed", message: `"${p.path}" isn't the file that you added. If you didn't replace it yourself, something else did. Use it anyway?`,
      buttons: [{ label: "Use the new file", value: true, kind: "danger" }, { label: "Cancel", value: null }],
    });
    if (!ok) return;
    const fresh = entryFor(p.path, await app.call("plugin_inspect", { path: p.path }), []);
    Object.assign(p, { sha256: fresh.sha256, pack: fresh.pack, configure: fresh.configure, fields: fresh.fields });
    sums[sel] = p.sha256;
    markDirty();
    draw();
  });
  const remove = button("Remove", "Take it off the list; its file stays", () => {
    list.splice(sel, 1);
    sums?.splice(sel, 1);
    sel = Math.min(sel, list.length - 1);
    markDirty();
    draw();
  });

  const state = (i) => (!sums ? "" : sums[i] === null ? "file not found" : sums[i] !== list[i].sha256 ? "changed: not used" : "");

  function draw() {
    body.replaceChildren(...list.map((p, i) => {
      const uses = p.kind === "wcx" || p.kind === "wlx"
        ? el("input", { type: "text", value: p.extensions.join(", "), placeholder: p.kind === "wcx" ? "extensions, e.g. iso" : "all files", spellcheck: false, ariaLabel: `Extensions of ${p.name}` })
        : el("span", { textContent: p.kind === "wdx" ? `${p.fields.length} field(s): [=${p.name}.…]` : "in the drive list" });
      uses.addEventListener("change", () => {
        p.extensions = typedExtensions(uses.value);
        uses.value = p.extensions.join(", ");
        markDirty();
      });
      const row = el("tr", { className: i === sel ? "sel" : "", title: p.path }, el("td", { textContent: p.name }), el("td", { textContent: KINDS[p.kind] }), el("td", {}, uses), el("td", { className: "warn", textContent: state(i) }));
      row.addEventListener("mousedown", () => {
        if (sel === i) return;
        sel = i;
        for (const r of body.children) r.classList.toggle("sel", r === row);
        buttons();
      });
      return row;
    }));
    if (!list.length) body.append(el("tr", {}, el("td", { colSpan: 4, className: "opt-muted", textContent: "No plugins" })));
    buttons();
  }
  function buttons() {
    const live = app.isOn();
    add.disabled = !live || !on.checked;
    hint.textContent = on.checked && !live ? "Press Apply to switch plugins on; then you can add one." : "";
    configure.disabled = !live || sel < 0 || !list[sel].configure;
    accept.hidden = sel < 0 || !sums || sums[sel] === null || sums[sel] === list[sel].sha256;
    accept.disabled = !live;
    remove.disabled = sel < 0;
  }
  const hint = el("p", { className: "opt-note" });

  draw();
  if (list.length) {
    app.call("plugin_sums", { paths: list.map((p) => p.path) }).then((s) => {
      sums = s;
      draw();
    }, () => {});
  }
  // Apply leaves the dialog open: the switch may be live after it.
  const watch = setInterval(() => (body.isConnected ? buttons() : seen && clearInterval(watch)), 400);
  let seen = false;
  setTimeout(() => (seen = true), 1000);
  return [
    el("label", { className: "opt-row pack-check" }, on, "Use plugins"),
    el("div", { className: "opt-note", textContent: "Plugins are other people's programs, with all your rights on this PC. They stay off until you switch them on, and only those that you add here are ever loaded. Each runs in a process of its own, so a crash doesn't take Catamaran with it." }),
    hint,
    el("div", { className: "pk-editor plugins" }, el("table", {}, el("thead", {}, el("tr", {}, ...["Name", "Kind", "Used for", ""].map((t) => el("th", { textContent: t })))), body),
      el("div", { className: "cs-buttons" }, add, configure, accept, remove)),
    problem,
  ];
}
