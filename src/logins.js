// Saved logins: the dialogs for the master password, and their part of Options > FTP. What is
// saved (passwords, key passphrases, secret keys of the connections) is kept by Rust, encrypted
// in one file (logins.rs in the engine, ftp.rs in the app), and never comes back to the window:
// here are only the names.

import { ask, el } from "./dialog.js";
import { masterProblem } from "./ftp.js";
import { modal } from "./packdialog.js";

/** app (set by main.js): { call, errText, settings, saveSettings } */
let app = null;
export const setLoginsHost = (a) => (app = a);

const field = (label) => el("input", { type: "password", value: "", ariaLabel: label, spellcheck: false, autocomplete: "new-password" });
const row = (label, node) => el("div", { className: "pack-row" }, el("span", { textContent: label }), node);
const form = (title, done, finish, okLabel, ...nodes) => {
  const ok = el("button", { type: "submit", textContent: okLabel, className: "primary" });
  const cancel = el("button", { type: "button", textContent: "Cancel" });
  cancel.addEventListener("click", () => finish(null));
  const f = el("form", { method: "dialog" }, el("h2", { textContent: title }), ...nodes, el("div", { className: "buttons" }, ok, cancel));
  f.addEventListener("submit", (e) => {
    e.preventDefault();
    done();
  });
  return el("dialog", { className: "modal ftp-form logins-form" }, f);
};

/**
 * Opens the saved logins: asks for the master password, or the first time for a new one. True
 * when they are open.
 */
export async function unlock() {
  const state = await app.call("logins_state", { name: null });
  if (state.open) return true;
  const opened = await modal((finish) => {
    const first = field("Master password");
    const second = field("The master password again");
    const problem = el("p", { className: "pack-problem", role: "alert" });
    first.dataset.first = "";
    const done = async () => {
      problem.textContent = state.exists ? "" : masterProblem(first.value, second.value);
      if (problem.textContent) return;
      try {
        await app.call("logins_unlock", { master: first.value });
        finish(true);
      } catch (err) {
        problem.textContent = app.errText(err);
        first.select();
      }
    };
    return state.exists
      ? form("Saved logins", done, finish, "Unlock", el("p", { textContent: "Your saved logins are locked. Type the master password to use them." }), row("Master password:", first), problem)
      : form("Saved logins: choose a master password", done, finish, "Save",
        el("p", { textContent: "Catamaran keeps the passwords you save for your connections in one file, encrypted with a master password that only you know. It asks for it once after each start, when a saved login is first needed." }),
        el("p", { className: "opt-muted", textContent: "Nobody can get a forgotten master password back: the saved logins would have to be deleted and typed again." }),
        row("Master password:", first), row("Once more:", second), problem);
  });
  return opened === true;
}

/** Whether a saved login can be changed or taken away now: open, or none there to open. */
export async function loginsReady() {
  const state = await app.call("logins_state", { name: null });
  return state.open || !state.exists || unlock();
}

/** Opens the saved logins if the password of the connection `name` is in them and they are locked. */
export async function unlockFor(name) {
  const state = await app.call("logins_state", { name });
  if (!state.has && state.exists && !state.open) await unlock();
}

const changeMaster = () => modal((finish) => {
  const old = field("The master password until now");
  const first = field("New master password");
  const second = field("The new master password again");
  const problem = el("p", { className: "pack-problem", role: "alert" });
  old.dataset.first = "";
  const done = async () => {
    problem.textContent = masterProblem(first.value, second.value);
    if (problem.textContent) return;
    try {
      await app.call("logins_change_master", { old: old.value, new: first.value });
      finish(true);
    } catch (err) {
      problem.textContent = app.errText(err);
      old.select();
    }
  };
  return form("Change the master password", done, finish, "Change", row("Until now:", old), row("New:", first), row("Once more:", second), problem);
});

/** Options > FTP > Saved logins. What it does happens at once: it isn't part of the draft. */
export function loginsEditor({ draft }) {
  const status = el("p");
  const list = el("select", { size: 5, ariaLabel: "Connections with a saved login", className: "logins-list" });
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
      await draw();
    });
    return b;
  };
  /** The connection no longer has a saved login: in the settings, and in the dialog's copy of them. */
  const unmark = (name) => {
    for (const from of [draft, app.settings]) for (const c of from.ftp?.connections ?? []) if (name === null || c.name?.toLowerCase() === name.toLowerCase()) c.savedPassword = false;
    app.saveSettings();
  };
  const open = button("Unlock…", "Type the master password", unlock);
  const lock = button("Lock", "Ask for the master password again before a saved login is used", () => app.call("logins_lock"));
  const forget = button("Forget this one", "Take the chosen connection's saved login away", async () => {
    const name = list.value;
    await app.call("ftp_save_password", { name, password: "" });
    unmark(name);
  });
  const change = button("Change master password…", "", changeMaster);
  const drop = button("Delete all…", "Throw all saved logins away, for instance when the master password is forgotten", async () => {
    const ok = await ask({
      title: "Delete all saved logins?", message: "The file of saved logins is deleted. Your connections stay; their passwords are asked for again when you connect. This can't be undone.",
      buttons: [{ label: "Delete them", value: true, kind: "danger" }, { label: "Cancel", value: null }],
    });
    if (!ok) return;
    const marked = (app.settings.ftp?.connections ?? []).filter((c) => c.savedPassword).map((c) => c.name);
    await app.call("logins_delete_all");
    for (const name of marked) await app.call("ftp_save_password", { name, password: "" }).catch(() => {}); // what an earlier version kept elsewhere
    unmark(null);
  });
  list.addEventListener("change", () => (forget.disabled = !list.value));

  async function draw() {
    let state = { exists: false, open: false };
    let names = [];
    try {
      state = await app.call("logins_state", { name: null });
      if (state.open) names = await app.call("logins_names");
    } catch (err) {
      problem.textContent = app.errText(err);
    }
    status.textContent = !state.exists ? "Nothing is saved yet. Tick \"Save the password\" when you log in to a server, or type it in the connection's settings."
      : !state.open ? "Locked. Unlock to see which connections have a saved login."
        : names.length ? `Open. Saved for ${names.length === 1 ? "this connection" : `these ${names.length} connections`}:` : "Open. Nothing is saved in it.";
    list.replaceChildren(...names.map((n) => el("option", { value: n, textContent: n })));
    list.style.display = names.length ? "" : "none";
    open.style.display = state.exists && !state.open ? "" : "none";
    lock.style.display = forget.style.display = state.open ? "" : "none";
    change.style.display = drop.style.display = state.exists ? "" : "none";
    forget.disabled = !list.value;
  }
  draw();
  return [
    el("p", { className: "opt-note", textContent: "Passwords, key passphrases and secret keys that you save for your connections are kept in one file in the settings folder, encrypted with a master password that only you know. Catamaran asks for it once after each start, when a saved login is first needed. It keeps nothing else there: it is no password manager." }),
    status, list, el("div", { className: "buttons logins-buttons" }, open, lock, forget, change, drop), problem];
}
