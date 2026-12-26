// Net > FTP: the dialogs, the open connections, and what the panels' commands do on a server.
// The rules without a window are in ftp.js, the client is in Rust (ftp.rs).

import { ask, el, progress } from "./dialog.js";
import { cleanConnections, cleanName, freeName, ftpParent, ftpParts, ftpPath, ftpShown, ftpTyped, isFtp, parseAddress, parseDownloadList, serverFor } from "./ftp.js";
import { modal } from "./packdialog.js";
import { PLACE, placesOf } from "./plugins.js";

/**
 * app: { call, listen, settings, saveSettings, flash, active, other, load, refresh, refreshAll, fullName, describeItems, nameList, opHead,
 * errText, runOp, report, lastRealDir(p), realDir(p), fillDrives, pickFile(options), readList(path), queue }
 */
export function createFtp(app) {
  const { call, settings, flash, fullName, errText } = app;
  /** name -> { id, home, conn } */
  const open = new Map();
  const connections = () => (settings.ftp.connections = cleanConnections(settings.ftp.connections));
  const names = () => [...open.keys()].filter((n) => !n.startsWith(PLACE));
  const places = () => placesOf(settings.plugins).map((p) => PLACE + p.name);

  // ---------- Connecting ----------

  /** Connects `conn`, asking for what is missing; the open connection, or null. */
  async function connect(conn, password = "") {
    const had = open.get(conn.name);
    if (had) return had;
    let save = false;
    for (;;) {
      const prog = progress(`Connecting to ${conn.host}…`, () => call("ftp_cancel_connect").catch(() => {}));
      const unlisten = await app.listen?.("ftp-wait", ({ payload: [attempt, why] }) => prog.update(`${why}\nAttempt ${attempt} of ${settings.ftp.retries}…`));
      let error;
      try {
        const got = await call("ftp_connect", { server: serverFor(conn, settings.ftp, password), saved: conn.savedPassword ? conn.name : null });
        const session = { ...got, conn };
        open.set(conn.name, session);
        if (save) await keepPassword(conn, password);
        app.fillDrives();
        return session;
      } catch (err) {
        error = err;
      } finally {
        unlisten?.();
        prog.close();
      }
      if (error?.kind === "certificate") {
        if (!(await trust(conn, error.message))) return null;
      } else if (error?.kind === "password") {
        const answer = await login(conn, error.message, !!password || conn.savedPassword);
        if (!answer) return null;
        ({ password, save } = answer);
        conn.user = answer.user;
      } else {
        if (error?.message !== "Cancelled") await ask({ title: "Couldn't connect", message: errText(error) });
        return null;
      }
    }
  }

  async function keepPassword(conn, password) {
    try {
      await call("ftp_save_password", { name: conn.name, password });
      conn.savedPassword = password !== "";
      app.saveSettings();
    } catch (err) {
      await ask({ title: "The password isn't saved", message: errText(err) });
    }
  }

  /** The server's certificate isn't one Windows trusts: the user decides, and it is remembered. */
  async function trust(conn, message) {
    const [fingerprint, why] = message.split("\n");
    const reason = why?.replace(/\s*\(os error [^)]*\)\s*$/, "").replace(/\.$/, "");
    const ok = await ask({
      title: conn.trusted ? "The server's certificate has changed" : "Unknown certificate",
      message: `Windows doesn't trust the certificate of ${conn.host}: ${reason}. Somebody could be pretending to be this server. Connect only if this fingerprint is the server's:`,
      detail: [fingerprint],
      wide: true,
      buttons: [{ label: "Connect and trust it", value: true, kind: "danger" }, { label: "Cancel", value: null }],
    });
    if (!ok) return false;
    conn.trusted = fingerprint;
    app.saveSettings();
    return true;
  }

  const field = (type, value, label, more = {}) => el("input", { type, value, ariaLabel: label, spellcheck: false, autocomplete: "off", ...more });
  const row = (label, ...nodes) => el("div", { className: "pack-row" }, el("span", { textContent: label }), ...nodes);
  const check = (label, checked) => {
    const box = el("input", { type: "checkbox", checked });
    return [box, el("label", { className: "pack-check" }, box, label)];
  };
  const buttons = (...list) => el("div", { className: "buttons" }, ...list.map(([label, run, kind = ""]) => {
    const b = el("button", { type: "button", textContent: label, className: kind });
    b.addEventListener("click", run);
    return b;
  }));
  const form = (title, submit, ...nodes) => {
    const f = el("form", { method: "dialog" }, el("h2", { textContent: title }), ...nodes);
    f.addEventListener("submit", (e) => {
      e.preventDefault();
      submit();
    });
    return el("dialog", { className: "modal ftp-form" }, f);
  };

  const login = (conn, why, again) => modal((finish) => {
    const user = field("text", conn.user, "User name", { placeholder: "anonymous" });
    const secret = field("password", "", "Password", { autocomplete: "new-password" });
    const [save, saveRow] = check("Save the password (Windows Credential Manager)", false);
    save.disabled = !connections().some((c) => c.name === conn.name);
    (conn.user ? secret : user).dataset.first = "";
    const done = () => finish({ user: user.value.trim(), password: secret.value, save: save.checked });
    return form(`Log in to ${conn.host}`, done, el("p", { textContent: again ? why : "The server wants a password." }),
      conn.tls ? "" : el("p", { className: "opt-muted", textContent: "This connection isn't encrypted: the password can be read on the way." }),
      row("User name:", user), row("Password:", secret), saveRow,
      buttons(["Log in", done, "primary"], ["Cancel", () => finish(null)]));
  });

  /** Opens `conn` in panel `p`, and its local folder in the other one. */
  async function show(p, conn, password) {
    const session = await connect(conn, password);
    if (!session) return;
    const dir = conn.remoteDir.trim() || session.home;
    if (!(await app.load(p, ftpPath(conn.name, dir))) && dir !== session.home) await app.load(p, ftpPath(conn.name, session.home));
    const q = p === app.active() ? app.other() : app.active();
    if (conn.localDir.trim() && !isFtp(q.path)) await app.load(q, conn.localDir.trim());
  }

  // ---------- Dialogs ----------

  /** Net > FTP Connect: the saved connections. */
  async function connectDialog() {
    const p = app.active();
    let sel = Math.max(0, connections().findIndex((c) => c.name === settings.ftp.last));
    for (;;) {
      const answer = await modal((finish) => {
        const list = connections();
        const box = el("ul", { className: "be-list ftp-list", tabIndex: 0, ariaLabel: "Connections" });
        box.dataset.first = "";
        const draw = () => {
          box.replaceChildren(...list.map((c, i) => {
            const li = el("li", { className: i === sel ? "sel" : "", textContent: `${c.name}${open.has(c.name) ? "  (connected)" : ""}` });
            li.append(el("small", { textContent: `${c.user || "anonymous"}@${c.host}${c.port === 21 ? "" : `:${c.port}`}` }));
            li.addEventListener("mousedown", () => { sel = i; draw(); });
            li.addEventListener("dblclick", () => finish("connect"));
            return li;
          }));
          for (const b of needSel) b.disabled = !list[sel];
          box.children[sel]?.scrollIntoView({ block: "nearest" });
        };
        box.addEventListener("keydown", (e) => {
          const to = { ArrowUp: sel - 1, ArrowDown: sel + 1, Home: 0, End: list.length - 1 }[e.key];
          if (e.key === "Enter" && list[sel]) finish("connect");
          else if (e.key === "Delete" && list[sel]) finish("delete");
          else if (to == null) return;
          else { sel = Math.min(Math.max(to, 0), list.length - 1); draw(); }
          e.preventDefault();
        });
        const row = buttons(["Connect", () => finish("connect"), "primary"], ["New connection…", () => finish("new")], ["New address…", () => finish("url")],
          ["Duplicate", () => finish("copy")], ["Edit…", () => finish("edit")], ["Delete…", () => finish("delete")], ["Cancel", () => finish(null)]);
        const needSel = ["Connect", "Duplicate", "Edit…", "Delete…"].map((t) => [...row.children].find((b) => b.textContent === t));
        const dlg = form("Connect to FTP server", () => {}, el("div", { className: "ftp-body" }, box, row));
        draw();
        return dlg;
      });
      const conn = connections()[sel];
      if (!answer) return;
      if (answer === "url") return quickDialog();
      if (answer === "connect") {
        settings.ftp.last = conn.name;
        return show(p, conn);
      }
      if (answer === "delete") {
        if (!(await ask({ title: "Delete connection", message: `Delete the connection "${conn.name}" from this list? Nothing on the server changes.`, buttons: [{ label: "Delete", value: true, kind: "danger" }, { label: "Cancel", value: null }] }))) continue;
        if (conn.savedPassword) await call("ftp_save_password", { name: conn.name, password: "" }).catch(() => {});
        settings.ftp.connections.splice(sel, 1);
        sel = Math.max(0, Math.min(sel, settings.ftp.connections.length - 1));
        app.saveSettings();
        continue;
      }
      const was = answer === "new" ? null : answer === "copy" ? { ...conn, name: freeName(conn.name, names2()), savedPassword: false } : conn;
      const edited = await editDialog(was, answer === "edit");
      if (!edited) continue;
      if (answer === "edit") Object.assign(conn, edited.conn);
      else sel = settings.ftp.connections.push(edited.conn) - 1;
      const now = settings.ftp.connections[sel];
      if (edited.password) await keepPassword(now, edited.password);
      app.saveSettings();
    }
  }
  const names2 = () => connections().map((c) => c.name);

  /** One connection's settings; { conn, password } or null. */
  const editDialog = (c, existing) => modal((finish) => {
    const name = field("text", c?.name ?? "", "Name");
    name.dataset.first = "";
    const host = field("text", c ? c.host + (c.port === 21 ? "" : `:${c.port}`) : "", "Server", { placeholder: "ftp.example.org or ftp.example.org:2121" });
    const user = field("text", c?.user ?? "", "User name", { placeholder: "anonymous" });
    const secret = field("password", "", "Password", { autocomplete: "new-password", placeholder: c?.savedPassword ? "saved (type to change it)" : "empty: ask when connecting" });
    const [forget, forgetRow] = check("Forget the saved password", false);
    const [tls, tlsRow] = check("Encrypt (FTP over TLS)", c?.tls ?? true);
    const [passive, passiveRow] = check("Passive mode (needed behind most routers and firewalls)", c?.passive ?? settings.ftp.passive);
    const remote = field("text", c?.remoteDir ?? "", "Folder on the server", { placeholder: "the server's own choice" });
    const local = field("text", c?.localDir ?? "", "Local folder", { placeholder: "leave the other panel as it is" });
    const problem = el("p", { className: "pack-problem", role: "alert" });
    const done = async () => {
      const at = parseAddress(host.value);
      const called = cleanName(name.value) || at?.host;
      const taken = names2().some((n) => n.toLowerCase() === called?.toLowerCase() && !(existing && n === c.name));
      problem.textContent = !at ? "Enter the server's address" : taken ? "There is a connection with this name already" : existing && open.has(c.name) && called !== c.name ? "Disconnect before you give it another name" : "";
      if (problem.textContent) return;
      let saved = c?.savedPassword ?? false;
      if (existing && saved && (forget.checked || called !== c.name)) {
        await (forget.checked ? call("ftp_save_password", { name: c.name, password: "" }) : call("ftp_rename_password", { from: c.name, to: called })).catch(() => { saved = false; });
        saved &&= !forget.checked;
      }
      const conn = { name: called, host: at.host, port: at.port, user: user.value.trim() || at.user, tls: tls.checked || at.tls, passive: passive.checked, remoteDir: remote.value.trim() || at.dir, localDir: local.value.trim(), savedPassword: saved,
        trusted: c && c.host === at.host && c.port === at.port ? c.trusted : "" };
      finish({ conn, password: secret.value || at.password });
    };
    return form(existing ? "FTP connection" : "New FTP connection", done, row("Name:", name), row("Server:", host), tlsRow, row("User name:", user), row("Password:", secret),
      c?.savedPassword ? forgetRow : "", el("p", { className: "opt-muted", textContent: "A password is kept in the Windows Credential Manager, never in the settings file." }),
      row("Server folder:", remote), row("Local folder:", local), passiveRow, problem, buttons(["OK", done, "primary"], ["Cancel", () => finish(null)]));
  });

  /** Net > FTP New Connection: an address, connected once and not saved. */
  async function quickDialog() {
    const p = app.active();
    const answer = await modal((finish) => {
      const address = field("text", settings.ftp.lastAddress ?? "", "Address", { placeholder: "ftp://user@ftp.example.org/folder" });
      address.dataset.first = "";
      const [anonymous, anonymousRow] = check("Anonymous (no user name)", true);
      const [tls, tlsRow] = check("Encrypt (FTP over TLS)", true);
      const [passive, passiveRow] = check("Passive mode", settings.ftp.passive);
      const problem = el("p", { className: "pack-problem", role: "alert" });
      const seen = () => { if (parseAddress(address.value)?.user) anonymous.checked = false; };
      address.addEventListener("input", seen);
      seen();
      const done = () => {
        const at = parseAddress(address.value);
        if (!at) return void (problem.textContent = "Enter the server's address");
        finish({ at, anonymous: anonymous.checked, tls: tls.checked || at.tls, passive: passive.checked });
      };
      return form("FTP: new connection", done, row("Address:", address), anonymousRow, tlsRow, passiveRow, problem, buttons(["Connect", done, "primary"], ["Cancel", () => finish(null)]));
    });
    if (!answer) return;
    const { at } = answer;
    settings.ftp.lastAddress = `ftp://${at.user && !answer.anonymous ? `${encodeURIComponent(at.user)}@` : ""}${at.host}${at.port === 21 ? "" : `:${at.port}`}${at.dir}`; // without the password
    app.saveSettings();
    const conn = { ...cleanConnections([{ host: at.host, port: at.port }])[0], user: answer.anonymous ? "" : at.user, tls: answer.tls, passive: answer.passive, remoteDir: at.dir };
    conn.name = freeName(cleanName(at.host), [...names(), ...names2()]);
    if (!answer.anonymous && !at.password) {
      const got = await login(conn, "", false);
      if (!got) return;
      conn.user = got.user;
      at.password = got.password;
    }
    await show(p, conn, at.password);
  }

  /** Net > FTP Disconnect: closes the active panel's connection (or the only one). */
  async function disconnect() {
    const p = app.active();
    const name = isFtp(p.path) ? ftpParts(p.path).name : open.size === 1 ? names()[0] : null;
    if (!name) return flash(p, open.size ? "Go to the panel with the server you want to leave" : "No FTP connection is open");
    const session = open.get(name);
    open.delete(name);
    for (const [path, e] of edits) if (e.name === name) edits.delete(path);
    for (const q of [app.active(), app.other()]) {
      if (isFtp(q.path) && ftpParts(q.path).name === name) await app.load(q, app.lastRealDir(q));
    }
    app.fillDrives();
    if (session) await to(session, "disconnect", {}).catch(() => {});
    flash(p, `Disconnected from ${name.replace(PLACE, "")}`);
  }

  // ---------- Panels ----------

  /** A file system plugin asks its user something: 1 name, 2 password, 8 OK, 9 yes / no, 10 OK / cancel; else text. */
  app.listen?.("plugin-ask", async ({ payload: q }) => {
    const message = q.text || q.title || "The plugin asks:";
    let answer = null;
    if (q.kind >= 8 && q.kind <= 10) {
      const buttons = { 8: ["OK"], 9: ["Yes", "No"], 10: ["OK", "Cancel"] }[q.kind].map((label, i) => ({ label, value: i ? null : "1", ...(i ? {} : { kind: "primary" }) }));
      answer = await ask({ title: q.title || "Plugin", message, buttons });
    } else {
      answer = await modal((finish) => {
        const text = field(q.kind === 2 || q.kind === 5 ? "password" : "text", q.value, message);
        text.dataset.first = "";
        return form(q.title || "Plugin", () => finish(text.value), el("p", { textContent: message }), text, buttons(["OK", () => finish(text.value), "primary"], ["Cancel", () => finish(null)]));
      });
    }
    call("plugin_answer", { answer });
  });

  /** The plugin of a panel name `@name`, opened. */
  async function place(name) {
    const plugin = placesOf(settings.plugins).find((p) => p.name.toLowerCase() === name.slice(1).toLowerCase());
    if (!plugin) throw new Error(`There is no file system plugin named ${name.slice(1)} (Options > Plugins)`);
    const session = { ...(await call("place_connect", { path: plugin.path })), conn: { name, plugin: plugin.path } };
    open.set(name, session);
    return session;
  }
  /** The same requests go to servers and to plugins. */
  const to = (session, what, args) => call(`${session.conn.plugin ? "place" : "ftp"}_${what}`, { id: session.id, ...args });

  /** The connection of a panel path; connects again when it is a saved one (tabs, hotlist). */
  async function sessionOf(path) {
    const { name } = ftpParts(path);
    if (name.startsWith(PLACE) && !open.has(name)) return place(name);
    const conn = open.get(name)?.conn ?? connections().find((c) => c.name.toLowerCase() === name.toLowerCase());
    const session = open.get(name) ?? (conn && await connect(conn));
    if (!session) throw new Error(conn ? `Not connected to ${name}` : `There is no FTP connection named ${name}`);
    return session;
  }

  const remote = (p, it) => ({ path: `${ftpParts(p.path).dir.replace(/\/$/, "")}/${fullName(it)}`, isDir: it.isDir && it.kind !== "link", size: it.size, modified: it.modified });

  /** What `list_dir` gives for a folder here. */
  async function list(path, sort) {
    const entries = await to(await sessionOf(path), "list", { dir: ftpParts(path).dir, sort, hidden: settings.ftp.hidden });
    return { path: ftpPath(ftpParts(path).name, ftpParts(path).dir), parent: ftpParent(path), entries };
  }

  const isDir = (path) => list(path).then(() => true, () => false);

  /** The work of an F5 / F6 with a server on one side, for runOp and the queue. */
  function download(p, items, destDir, targetName, overwrite, take, background) {
    return async () => to(await sessionOf(p.path), "download", { items: items.map((it) => remote(p, it)), destDir, targetName, overwrite, take, background });
  }
  function upload(sources, dest, targetName, overwrite, take, background) {
    return async () => to(await sessionOf(dest), "upload", { sources, dir: ftpParts(dest).dir, targetName, overwrite, take, background });
  }

  async function remove(p, items) {
    const what = app.describeItems(items);
    const ok = await ask({
      title: "Delete on the server", message: app.opHead(`Delete ${what} on the server? There is no Recycle Bin: this can't be undone.`, ftpShown(p.path)), detail: app.nameList(items),
      buttons: [{ label: "Delete", value: true, kind: "danger" }, { label: "Cancel", value: null }],
    });
    if (!ok) return;
    const result = await app.runOp(`Deleting ${what}…`, async () => to(await sessionOf(p.path), "delete", { items: items.map((it) => remote(p, it)) }), [p.path]);
    await app.refreshAll();
    await app.report(p, "Couldn't delete", "Deleted", result);
  }

  async function makeFolder(p) {
    const name = (await ask({ title: "New folder", message: `Create a folder in ${ftpShown(p.path)}:`, input: "", buttons: [{ label: "Create", kind: "primary" }, { label: "Cancel", value: null }] }))?.trim();
    if (!name) return;
    try {
      await to(await sessionOf(p.path), "make_folder", { path: remote(p, { name, ext: "" }).path });
      await app.refreshAll();
      app.refresh(p, name);
    } catch (err) {
      await ask({ title: "Couldn't create the folder", message: errText(err) });
    }
  }

  async function rename(p, it, name) {
    if (/[/\\]/.test(name)) throw new Error("Names can't contain / or \\");
    await to(await sessionOf(p.path), "rename", { isDir: it.isDir, from: remote(p, it).path, to: remote(p, { name, ext: "" }).path });
    return name;
  }

  async function tempCopy(p, it) {
    const session = await sessionOf(p.path);
    const result = await app.runOp(`Downloading "${fullName(it)}"…`, () => to(session, "temp_copy", { item: remote(p, it) }), [p.path]);
    if (result.ok) return result.value;
    if (errText(result.error) === "Cancelled") return null;
    throw result.error;
  }

  // ---------- F4: files being edited ----------

  /** Copy here -> { name, dest, file, stamp }; looked at when the window gets the focus. */
  const edits = new Map();

  async function edit(p, it) {
    const path = await tempCopy(p, it);
    if (path) edits.set(path, { name: ftpParts(p.path).name, dest: p.path, file: fullName(it), stamp: await call("ftp_file_stamp", { path }) });
    return path;
  }

  let asking = false;
  /** Offers to send back what an editor has saved. */
  async function checkEdits() {
    if (asking || !settings.edit.reupload) return;
    asking = true;
    try {
      for (const [path, e] of edits) {
        const now = await call("ftp_file_stamp", { path }).catch(() => null);
        if (!now || now === e.stamp) continue;
        e.stamp = now;
        const ok = await ask({ title: "File changed", message: `"${e.file}" was changed. Send it back to ${ftpShown(e.dest)}, over the one there?`, buttons: [{ label: "Upload", value: true, kind: "primary" }, { label: "Not now", value: null }] });
        if (!ok) continue;
        const result = await app.runOp(`Uploading "${e.file}"…`, upload([path], e.dest, e.file, "replace", false, false), [e.dest]);
        await app.refreshAll();
        await app.report(app.active(), "Couldn't upload", "Uploaded", result);
      }
    } finally {
      asking = false;
    }
  }

  // ---------- The rest of the menu ----------

  function toggleHidden() {
    settings.ftp.hidden = !settings.ftp.hidden;
    app.saveSettings();
    for (const p of [app.active(), app.other()]) if (isFtp(p.path)) app.refresh(p);
    flash(app.active(), settings.ftp.hidden ? "FTP: names that begin with a dot are shown" : "FTP: names that begin with a dot are hidden");
  }

  /** Net > FTP Download From List: a text file with one address a line. */
  async function downloadList() {
    const p = app.active();
    const file = await app.pickFile({ title: "FTP: download from list" });
    if (!file) return;
    let list;
    try {
      list = parseDownloadList(await call("ftp_read_list", { path: file }));
    } catch (err) {
      return flash(p, errText(err), true);
    }
    if (!list.items.length) return ask({ title: "FTP: download from list", message: "There are no FTP addresses in this file. It needs one a line, such as ftp://user@ftp.example.org/folder/file.zip" });
    const dest = settings.ftp.downloadTo.trim() || app.realDir(p);
    const go = await ask({
      title: "FTP: download from list", message: `Download ${list.items.length} file(s) to:`, input: dest,
      detail: [...list.items.slice(0, 20).map((i) => `${i.host}${i.path}`), ...(list.bad.length ? [`Not understood: ${list.bad.length} line(s)`] : [])],
      buttons: [{ label: "Download", kind: "primary" }, { label: "Cancel", value: null }],
    });
    if (!go?.trim()) return;
    const total = { files: 0, dirs: 0, bytes: 0, skipped: 0, errors: list.bad.map((l) => `Not understood: ${l}`), moreErrors: 0, cancelled: false };
    for (const item of list.items) {
      // A saved connection for this server and user knows the password and the encryption.
      const known = [...open.values()].map((s) => s.conn).concat(connections()).find((c) => c.host.toLowerCase() === item.host.toLowerCase() && c.port === item.port && (!item.user || c.user === item.user));
      const conn = known ?? { ...cleanConnections([{ host: item.host, port: item.port }])[0], user: item.user, tls: item.tls, passive: settings.ftp.passive, name: freeName(cleanName(item.host), [...names(), ...names2()]) };
      const was = open.has(conn.name);
      const session = await connect(conn, item.password);
      if (!session) {
        total.errors.push(`${item.host}${item.path}: not connected`);
        continue;
      }
      const destDir = item.target || go.trim();
      const result = await app.runOp(`Downloading ${item.path}…`, () => call("ftp_download", { id: session.id, items: [{ path: item.path, isDir: item.isDir, size: 0, modified: null }], destDir, targetName: null, overwrite: settings.confirm.overwrite ? "ask" : "replace", take: false, background: false }), [destDir]);
      if (!was && !known) {
        open.delete(conn.name);
        call("ftp_disconnect", { id: session.id }).catch(() => {});
      }
      if (!result.ok) {
        total.errors.push(`${item.host}${item.path}: ${errText(result.error)}`);
        continue;
      }
      for (const k of ["files", "dirs", "bytes", "skipped", "moreErrors"]) total[k] += result.value[k] ?? 0;
      total.errors.push(...result.value.errors);
      if ((total.cancelled ||= result.value.cancelled)) break;
    }
    app.fillDrives();
    await app.refreshAll();
    await app.report(p, "Couldn't download", "Downloaded", { ok: true, value: total });
  }

  /** After Options: plugins that are gone or switched off are closed. */
  function pluginsChanged() {
    for (const [name, session] of open) {
      if (!name.startsWith(PLACE) || places().includes(name)) continue;
      open.delete(name);
      to(session, "disconnect", {}).catch(() => {});
      for (const q of [app.active(), app.other()]) if (isFtp(q.path) && ftpParts(q.path).name === name) app.load(q, app.lastRealDir(q));
    }
    app.fillDrives();
  }

  return {
    places, pluginsChanged, connectDialog, quickDialog, disconnect, toggleHidden, downloadList, list, isDir, download, upload, remove, makeFolder, rename, tempCopy, edit, checkEdits,
    names, remotePath: (p, it) => remote(p, it).path, typed: (text) => ftpTyped(text, [...new Set([...names(), ...names2(), ...places()])]),
  };
}
