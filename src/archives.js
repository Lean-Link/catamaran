// Archives as the window sees them: which names are archives, paths into them, the sizes typed
// for split archives, external packers, and the passwords given in this session. No DOM.

let NAME, PATH;
/** The extensions that packer plugins open, besides our own formats (plugins.js). */
export function setPluginExtensions(extensions) {
  const all = ["zip", "7z", "rar", ...extensions].join("|");
  NAME = new RegExp(`\\.(?:${all})$|\\.(?:zip|7z)\\.001$`, "i");
  PATH = new RegExp(`^(.*?\\.(?:${all})(?:\\.001)?)(?:[\\\\/](.*))?$`, "i");
}
setPluginExtensions([]);

/** Whether a file of this name opens like a folder. */
export const isArchiveName = (name) => NAME.test(name);

/** `C:\x\a.zip\docs\img` -> { file: "C:\x\a.zip", inner: "docs/img" }; null for other paths. */
export function splitArchivePath(path) {
  const m = PATH.exec(path);
  return m && { file: m[1], inner: (m[2] ?? "").replace(/\\/g, "/").replace(/^\/+|\/+$/g, "") };
}

/** "100 MB", "4.7GB", "700m", "65536" -> bytes; null when it isn't a size. */
export function parseSize(text) {
  const m = /^\s*(\d+(?:[.,]\d+)?)\s*([kmgt]?)(?:i?b)?\s*$/i.exec(text);
  if (!m) return null;
  return Math.round(Number(m[1].replace(",", ".")) * 1024 ** (" kmgt".indexOf(m[2].toLowerCase() || " ")));
}

/** The user's external packers: [{ ext, pack, unpack }], extensions without a dot, each once. */
export function cleanPackers(list) {
  const seen = new Set();
  return (Array.isArray(list) ? list : []).flatMap((p) => {
    const ext = String(p?.ext ?? "").trim().replace(/^\.+/, "").toLowerCase();
    if (!/^[a-z0-9_-]{1,12}$/.test(ext) || seen.has(ext)) return [];
    seen.add(ext);
    return [{ ext, pack: String(p.pack ?? "").trim(), unpack: String(p.unpack ?? "").trim() }];
  });
}

/** The external packer for a file name, when it has a command for `what` ("pack" / "unpack"). */
export function packerFor(list, name, what) {
  const ext = /\.([^.\\/]+)$/.exec(name)?.[1].toLowerCase();
  return cleanPackers(list).find((p) => p.ext === ext && p[what]) ?? null;
}

/** `dest` with the extension of the chosen format instead of the one it has. */
export function withFormat(dest, format, known) {
  const m = /\.([^.\\/]+)$/.exec(dest);
  const stem = m && known.includes(m[1].toLowerCase()) ? dest.slice(0, m.index) : dest;
  return `${stem}.${format}`;
}

/**
 * Passwords of archives, kept in memory until the app closes. `run(archive, work)` calls
 * `work(password)` and asks for one as long as it fails with an error of kind "password"; it
 * resolves with null when the user gives none.
 */
export function createPasswords(askPassword) {
  const known = new Map();
  const key = (archive) => archive.toLowerCase();
  return {
    get: (archive) => known.get(key(archive)) ?? null,
    set: (archive, password) => known.set(key(archive), password),
    forget: (archive) => known.delete(key(archive)),
    /** `note`: a sentence for the question. */
    async run(archive, work, note = "") {
      for (;;) {
        const password = known.get(key(archive)) ?? null;
        try {
          return await work(password);
        } catch (err) {
          if (err?.kind !== "password") throw err;
          known.delete(key(archive));
          const typed = await askPassword(archive, password !== null, note);
          if (!typed) return null;
          known.set(key(archive), typed);
        }
      }
    },
  };
}
