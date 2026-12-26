// Files > Pack, Unpack and Test Archive(s), and copying, moving and deleting inside archives.
// The window's helpers come in as `app` (see createArchiveOps in main.js).
import { cleanPackers, createPasswords, isArchiveName, packerFor } from "./archives.js";
import { packFormats } from "./plugins.js";
import { lastSep } from "./paths.js";
import { packDialog, passwordDialog } from "./packdialog.js";

/**
 * app: { call, ask, flash, settings, active, other, targets, fullName, joinPath, baseName, folderName,
 *   resolvePath, realDir, destDirOf, samePath, opHead, nameList, describeItems, runOp, report, refreshAll, errText, numFmt, fmtBytes, transfer }
 */
export function createArchiveOps(app) {
  const { call, ask, flash, fullName, joinPath, baseName, describeItems, nameList, runOp, report } = app;
  const passwords = createPasswords(passwordDialog);
  const innerOf = (p, it) => (p.arc.inner ? `${p.arc.inner}/` : "") + fullName(it);

  /** `runOp` that asks for the archive's password when one is needed; null when none is given. */
  const runUnlocked = (title, archive, work, paths = [archive]) => passwords.run(archive, async (password) => {
    const result = await runOp(title, () => work(password), paths);
    if (!result.ok && result.error?.kind === "password") throw result.error;
    return result;
  });

  /** Makes sure the password of `archive` is known and right; false when none is given. */
  const unlock = async (archive, note) => (await passwords.run(archive, async (password) => {
    await call("unlock_archive", { archive, password });
    return true;
  }, note)) === true;

  /** How to pack, for the Rust side. */
  const options = (dest, more = {}) => {
    const seven = /\.7z$/i.test(dest);
    const s = app.settings.packer;
    return { level: seven ? s.sevenLevel : s.level, solid: s.solid, encryptNames: false, password: null, volume: null, ...more };
  };

  /** With "clean" results the items are unmarked. */
  const clean = (result) => result.ok && !result.value.cancelled && !result.value.errors.length;

  /** `given`: the items to pack instead of the marked ones (the context menu's). */
  async function pack(given = null) {
    const src = app.active();
    const dst = app.other();
    if (src.arc) return flash(src, "To pack files out of an archive, copy them (F5) to a folder or into another archive");
    const items = given ?? app.targets(src);
    if (!items.length) return flash(src, "Put the cursor on a file or folder first");
    const base = items.length === 1 ? baseName(items[0].name) : app.folderName(src.feed ? src.feed.root : src.path);
    const destDir = app.destDirOf(src, dst);
    const external = cleanPackers(app.settings.packer.external).filter((p) => p.pack);
    const formats = [["zip", "ZIP"], ["7z", "7-Zip (7z)"], ...external.filter((p) => !["zip", "7z"].includes(p.ext)).map((p) => [p.ext, `${p.ext.toUpperCase()} (external)`])];
    for (const f of packFormats(app.settings.plugins)) if (!formats.some(([v]) => v === f[0])) formats.push(f);
    const format = formats.some(([v]) => v === app.settings.packer.format) ? app.settings.packer.format : "zip";
    const answer = await packDialog({
      heading: app.opHead(`Pack ${describeItems(items)} into the archive:`, src.feed ? src.feed.root : src.path),
      detail: nameList(items), dest: joinPath(destDir, `${base}.${format}`), formats, format,
      settings: app.settings.packer, several: items.length > 1,
    });
    if (!answer) return;
    let dest = app.resolvePath(app.realDir(src), answer.dest.replace(/^"(.*)"$/, "$1"));
    if (!dest.toLowerCase().endsWith(`.${answer.format}`)) dest += `.${answer.format}`;
    // One archive per item, in the folder of the name given: a.txt -> a.zip, or a.txt.zip when
    // there is an a.doc too.
    const short = items.map((it) => baseName(it.name).toLowerCase());
    const nameOf = (it, i) => (short.indexOf(short[i]) === short.lastIndexOf(short[i]) ? baseName(it.name) : baseName(fullName(it)));
    const jobs = answer.each
      ? items.map((it, i) => ({ items: [it], dest: joinPath(dest.slice(0, lastSep(dest) + 1), `${nameOf(it, i)}.${answer.format}`) }))
      : [{ items, dest }];
    const kinds = await Promise.all(jobs.map((j) => call("path_kind", { path: j.dest }).catch(() => "missing")));
    const there = jobs.filter((_, i) => kinds[i] !== "missing");
    if (there.length) {
      const replace = await ask({
        title: "Pack files",
        message: there.length === 1 ? `${there[0].dest} already exists. Replace it with the new archive?` : `${there.length} of these archives already exist. Replace them?`,
        detail: there.length > 1 ? there.map((j) => j.dest) : null,
        buttons: [{ label: "Replace", value: true, kind: "danger" }, { label: "Cancel", value: null }],
      });
      if (!replace) return;
    }
    const tool = ["zip", "7z"].includes(answer.format) ? null : packerFor(app.settings.packer.external, dest, "pack");
    const total = { files: 0, dirs: 0, bytes: 0, skipped: 0, errors: [], moreErrors: 0, cancelled: false };
    for (const job of jobs) {
      const title = `Packing ${describeItems(job.items)}…`;
      const result = await runOp(title, () => tool
        ? call("run_packer", { command: tool.pack, archive: job.dest, names: job.items.map(fullName), folder: app.realDir(src) })
        : call("pack", {
          sources: job.items.map((it) => joinPath(src.path, fullName(it))), dest: job.dest, take: answer.take,
          options: options(job.dest, { password: answer.password, volume: answer.volume, encryptNames: answer.encryptNames, ...(answer.level === null ? {} : { level: answer.level }) }),
        }), answer.volume ? null : [job.dest, ...job.items.map((it) => joinPath(src.path, fullName(it)))]);
      if (!result.ok) {
        await app.refreshAll();
        return report(src, "Couldn't pack", "", result);
      }
      if (answer.password) passwords.set(job.dest, answer.password);
      else passwords.forget(job.dest);
      if (clean(result)) for (const it of job.items) src.marked.delete(fullName(it));
      for (const k of ["files", "dirs", "bytes", "skipped", "moreErrors"]) total[k] += result.value[k] ?? 0;
      total.errors.push(...result.value.errors);
      total.cancelled ||= result.value.cancelled;
      if (total.cancelled) break;
    }
    await app.refreshAll();
    await report(src, "Couldn't pack", jobs.length > 1 ? `Packed into ${jobs.length} archives:` : `Packed into ${app.folderName(dest)}:`, { ok: true, value: total });
  }

  const canUnpack = (it) => !it.isDir && (isArchiveName(fullName(it)) || packerFor(app.settings.packer.external, fullName(it), "unpack"));

  async function unpack() {
    const src = app.active();
    const dst = app.other();
    if (src.arc) return app.transfer("copy"); // inside an archive, F5 already extracts
    const items = app.targets(src).filter(canUnpack);
    if (!items.length) return flash(src, "Put the cursor on an archive (or mark some) to unpack it: zip, 7z or rar");
    const typed = (await ask({
      title: "Unpack",
      message: app.opHead(`Unpack ${describeItems(items)} to:`, src.feed ? src.feed.root : src.path),
      input: app.destDirOf(src, dst),
      detail: nameList(items),
      buttons: [{ label: "Unpack", kind: "primary" }, { label: "Cancel", value: null }],
    }))?.trim();
    if (!typed) return;
    const destDir = app.resolvePath(app.realDir(src), typed.replace(/^"(.*)"$/, "$1"));
    const overwrite = app.settings.confirm.overwrite ? "ask" : "replace";
    const total = { files: 0, dirs: 0, bytes: 0, skipped: 0, errors: [], moreErrors: 0, cancelled: false };
    for (const it of items) {
      const archive = joinPath(src.path, fullName(it));
      const title = `Unpacking "${fullName(it)}"…`;
      const tool = isArchiveName(fullName(it)) ? null : packerFor(app.settings.packer.external, archive, "unpack");
      const result = tool
        ? await runOp(title, () => call("run_packer", { command: tool.unpack, archive, names: [], folder: destDir }), [archive, destDir])
        : await runUnlocked(title, archive, (password) => call("unpack", { archive, destDir, overwrite, password }), [archive, destDir]);
      if (!result) continue; // no password given: the others can still be unpacked
      if (!result.ok) {
        if (items.length === 1) return report(src, "Couldn't unpack", "", result);
        total.errors.push(app.errText(result.error));
        continue;
      }
      if (clean(result)) src.marked.delete(fullName(it));
      for (const k of ["files", "dirs", "bytes", "skipped", "moreErrors"]) total[k] += result.value[k] ?? 0;
      total.errors.push(...result.value.errors);
      total.cancelled ||= result.value.cancelled;
      if (total.cancelled) break;
    }
    await app.refreshAll();
    await report(src, "Couldn't unpack", "Unpacked", { ok: true, value: total });
  }

  async function test() {
    const p = app.active();
    const archives = p.arc
      ? [p.arc.file]
      : app.targets(p).filter((it) => !it.isDir && isArchiveName(fullName(it))).map((it) => joinPath(p.path, fullName(it)));
    if (!archives.length) return flash(p, "Put the cursor on an archive (or mark some) to test it: zip, 7z or rar");
    const s = { files: 0, bytes: 0, errors: [], moreErrors: 0, cancelled: false };
    for (const archive of archives) {
      const result = await runUnlocked(`Testing ${baseName(archive)}…`, archive, (password) => call("test_archive", { archive, password }));
      if (!result) {
        s.errors.push(`${archive}: not tested, no password was given`);
        continue;
      }
      if (!result.ok) return ask({ title: "Couldn't test", message: app.errText(result.error) });
      s.files += result.value.files;
      s.bytes += result.value.bytes;
      s.errors.push(...result.value.errors);
      s.moreErrors += result.value.moreErrors;
      s.cancelled ||= result.value.cancelled;
      if (s.cancelled) break;
    }
    const text = `${app.numFmt.format(s.files)} file(s) checked (${app.fmtBytes(s.bytes)})`;
    if (s.errors.length) {
      const detail = s.moreErrors ? [...s.errors, `…and ${s.moreErrors} more`] : s.errors;
      return ask({ title: "Archive test", message: `${s.cancelled ? "Cancelled. " : ""}${text}. These have problems:`, detail, wide: true });
    }
    return ask({ title: "Archive test", message: s.cancelled ? `Cancelled. ${text} so far, no problems.` : `${text}. No problems found.` });
  }

  /** F8 / Shift+F8 inside an archive: removes the items (there's no Recycle Bin for that). */
  async function remove(p, items) {
    if (p.arc.fixed) return flash(p, `Can't delete here: ${p.arc.fixed}`, true);
    const what = describeItems(items);
    const ok = await ask({
      title: "Delete from archive",
      message: app.opHead(`Delete ${what} from ${baseName(p.arc.file)}? This can't be undone.`, p.path),
      detail: nameList(items),
      buttons: [{ label: "Delete", value: true, kind: "danger" }, { label: "Cancel", value: null }],
    });
    if (!ok) return;
    const archive = p.arc.file;
    const names = items.map((it) => innerOf(p, it));
    const result = await runUnlocked(`Deleting ${what} from the archive…`, archive, (password) => call("archive_delete", { archive, items: names, password }));
    if (!result) return;
    if (result.ok && !result.value.cancelled) for (const it of items) p.marked.delete(fullName(it));
    await app.refreshAll();
    await report(p, "Couldn't delete", "Deleted from the archive:", result);
  }

  /** F5 / F6 with a target inside an archive: { file, inner } from splitArchivePath. */
  /** `note`: the panel whose status line reports (the source's, unless it stands for files from outside). */
  async function copyInto(src, items, into, move, note = src) {
    const title = move ? "Move into archive" : "Copy into archive";
    const list = (inner) => passwords.run(into.file, (password) => call("list_archive", { archive: into.file, inner, password }));
    // What is there: a folder that isn't there yet has nothing in the way.
    let listing;
    try {
      listing = await list(into.inner);
    } catch (err) {
      try {
        listing = { ...(await list("")), entries: [] };
      } catch {
        return ask({ title: move ? "Couldn't move" : "Couldn't copy", message: app.errText(err) });
      }
    }
    if (!listing) return;
    const fixed = listing.fixed ?? (move ? src.arc?.fixed : null);
    if (fixed) return ask({ title: move ? "Couldn't move" : "Couldn't copy", message: `This can't be done: ${fixed}.` });
    if (src.arc && app.samePath(src.arc.file, into.file)) return ask({ title, message: "Source and target are the same archive. Copy to a folder first." });
    const taken = new Set(listing.entries.map((e) => fullName(e).toLowerCase()));
    const clashes = items.filter((it) => taken.has(baseName(fullName(it)).toLowerCase()));
    if (clashes.length) {
      const replace = await ask({
        title,
        message: clashes.length === 1
          ? `"${fullName(clashes[0])}" is already in the archive. Replace it?`
          : `${clashes.length} items are already in the archive. Replace them (folders: the files of the same name inside)?`,
        detail: clashes.length > 1 ? nameList(clashes) : null,
        buttons: [{ label: "Replace", value: true, kind: "danger" }, { label: "Cancel", value: null }],
      });
      if (!replace) return;
    }
    // Into an encrypted archive, the new files are encrypted with the same password.
    if (listing.encrypted) {
      try {
        if (!await unlock(into.file, "The files you add are encrypted with it. ")) return;
      } catch (err) {
        return ask({ title: move ? "Couldn't move" : "Couldn't copy", message: app.errText(err) });
      }
    }
    const pack = (password) => options(into.file, { password });
    const work = src.arc
      ? () => runUnlocked(`Copying ${describeItems(items)}…`, src.arc.file, (password) =>
        call("archive_copy", { archive: src.arc.file, items: items.map((it) => innerOf(src, it)), password, dest: into.file, inner: into.inner, options: pack(passwords.get(into.file)) }), [src.arc.file, into.file])
      : () => runUnlocked(`Adding ${describeItems(items)} to ${baseName(into.file)}…`, into.file, (password) =>
        call("archive_add", { archive: into.file, inner: into.inner, sources: items.map((it) => app.fullPath(src, it)), take: move, options: pack(password) }), [into.file, ...items.map((it) => app.fullPath(src, it))]);
    let result = await work();
    if (!result) return;
    if (move && src.arc && clean(result)) {
      const gone = await runUnlocked(`Deleting ${describeItems(items)} from ${baseName(src.arc.file)}…`, src.arc.file, (password) =>
        call("archive_delete", { archive: src.arc.file, items: items.map((it) => innerOf(src, it)), password }));
      if (gone && !gone.ok) result = gone;
    }
    if (clean(result)) for (const it of items) src.marked.delete(fullName(it));
    await app.refreshAll();
    await report(note, "Couldn't add to the archive", move ? "Moved into the archive:" : "Added to the archive:", result);
    return result;
  }

  return { pack, unpack, test, remove, copyInto, passwords, unlock, runUnlocked };
}
