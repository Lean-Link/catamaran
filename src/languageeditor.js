// Options > Language: the language files in the settings folder, another file, and a new one to
// translate. The choice goes to draft.language, so Cancel drops it.

import { ask, el } from "./dialog.js";
import { parseLanguage, t } from "./i18n.js";

/** app (set by main.js): { call, errText, edit(path) } */
let app = null;
export const setLanguageHost = (a) => (app = a);

export function languageEditor({ draft, markDirty }) {
  draft.language ??= { file: "" };
  let files = [];
  const list = el("select", { size: 6, className: "lang-list", ariaLabel: "Language files" });
  const path = el("input", { type: "text", spellcheck: false, value: draft.language.file, ariaLabel: "Language file", placeholder: "English (built in)" });
  const status = el("p", { className: "opt-note", role: "status" });

  const choose = async (file) => {
    path.value = file;
    list.value = file;
    edit.disabled = !file;
    status.textContent = "";
    if (file !== draft.language.file) {
      draft.language.file = file;
      markDirty();
    }
    if (!file) return;
    try {
      const { texts, bad } = parseLanguage(await app.call("language_read", { path: file }));
      const { default: all } = await import("./strings.js");
      const done = all.filter((k) => Object.hasOwn(texts, k)).length;
      status.textContent = t(`${done} of ${all.length} texts are translated; the others stay English.`) + (bad.length ? ` ${t(`${bad.length} can't be used: they don't have the same {1}, {2}… as the English text.`)}` : "");
    } catch (err) {
      status.textContent = `${t("This file can't be used:")} ${app.errText(err)}`;
    }
  };
  const button = (textContent, title, run) => {
    const b = el("button", { type: "button", textContent, title });
    b.addEventListener("click", () => run().catch((err) => (status.textContent = app.errText(err))));
    return b;
  };
  const edit = button("Edit", "Open the language file in the editor (F4)", () => app.edit(draft.language.file));
  const browse = button(">>", "Choose a language file", async () => {
    const file = await app.call("pick_file", { title: "Choose a language file" });
    if (file) await choose(file);
  });
  const create = button("New…", "A file with all English texts, to translate", async () => {
    const name = (await ask({ title: "New language file", message: "Name of the language, for example Español:", input: "", buttons: [{ label: "Create", kind: "primary" }, { label: "Cancel", value: null }] }))?.trim();
    if (!name) return;
    const { default: all } = await import("./strings.js");
    const text = JSON.stringify({ language: name, texts: Object.fromEntries(all.map((k) => [k, ""])) }, null, 2);
    const file = await app.call("language_new", { name, text });
    await fill();
    await choose(file);
  });
  list.addEventListener("change", () => choose(list.value));
  path.addEventListener("change", () => choose(path.value.trim()));

  async function fill() {
    files = await app.call("language_files").catch(() => []);
    list.replaceChildren(new Option("English", ""), ...files.map((f) => new Option(f.language || f.path, f.path)));
    list.value = draft.language.file;
  }
  edit.disabled = !draft.language.file;
  fill().then(() => draft.language.file && choose(draft.language.file));
  return [list, el("div", { className: "opt-row lang-row" }, path, browse, edit, create), status,
    el("p", { className: "opt-note", textContent: "Messages from Windows and from the file engine, and lists that hold names, stay as they are. A language file is JSON; an empty translation means English." })];
}
