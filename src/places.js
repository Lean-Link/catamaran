// Places that aren't folders on a disk but open in a panel like one: Computer (the drives), Net
// (the computers Windows finds) and one computer's shared folders. Their items can be opened, not
// copied, renamed or deleted.

export const COMPUTER = "::computer";
export const NET = "::net";

/** `\\server` without a share. */
const isServer = (path) => /^\\\\[^\\/?.][^\\/]*[\\/]?$/.test(path ?? "");

export const isPlace = (path) => path === COMPUTER || path === NET || isServer(path);

export const placeTitle = (path) => (path === COMPUTER ? "Computer" : path === NET ? "Net" : path.replace(/[\\/]$/, ""));

const folder = (name, path, more = {}) => ({ name, ext: "", path, isDir: true, size: 0, modified: null, hidden: false, system: false, readonly: false, archive: false, ...more });

/** What the panel shows for a place, in the form `list_dir` gives. */
export async function placeListing(path, { call, drives, admin = false }) {
  if (path === COMPUTER) {
    return { path, parent: null, entries: (await drives()).map((d) => folder(d.root.replace(/\\$/, ""), d.root, { comment: d.label ?? "" })) };
  }
  if (path === NET) return { path, parent: COMPUTER, entries: (await call("net_computers")).map((c) => folder(c.path.replace(/^\\\\/, ""), c.path)) };
  const server = placeTitle(path);
  return { path: server, parent: NET, entries: (await call("net_shares", { server, admin })).map((s) => folder(s.path.split("\\").pop(), s.path)) };
}
