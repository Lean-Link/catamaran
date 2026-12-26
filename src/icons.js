// Line icons for the button bars: 16x16, drawn with the current text colour.
// Original simple shapes (no artwork from other programs).

const PATHS = {
  reread: "M13 8a5 5 0 1 1-1.5-3.5M13 2.5V6H9.5",
  back: "M10 3 5 8l5 5",
  forward: "M6 3l5 5-5 5",
  swap: "M3 5.5h9.5L10 3M13 10.5H3.5L6 13",
  target: "M1.5 3.5h5v9h-5zM9.5 3.5h5v9h-5zM7.2 8h1.6",
  hidden: "M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8ZM8 6.2a1.8 1.8 0 1 1 0 3.6 1.8 1.8 0 0 1 0-3.6Z",
  history: "M8 2.5a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11ZM8 5v3l2 1.5",
  hotlist: "M8 2l1.8 3.7 4 .6-2.9 2.8.7 4L8 11.2 4.4 13.1l.7-4L2.2 6.3l4-.6Z",
  newtab: "M1.5 5h4.5l1-2h6.5v10h-12zM8 7.5v3.5M6.25 9.25h3.5",
  compare: "M2.5 3h4.5v10H2.5zM9 3h4.5v10H9zM3.8 6.5h2M10.2 6.5h2M3.8 9.5h2",
  space: "M8 2.5a5.5 5.5 0 1 0 5.5 5.5H8ZM10 1.5a5 5 0 0 1 4.5 4.5H10Z",
  terminal: "M2 3h12v10H2zM4.5 6.5 6.5 8l-2 1.5M8 10h3",
  desktop: "M2 3h12v8H2zM6 14h4M8 11v3",
  theme: "M12.5 10A5.5 5.5 0 0 1 6 3.5a5.5 5.5 0 1 0 6.5 6.5Z",
  help: "M8 2.5a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11ZM6.5 6.3a1.6 1.6 0 1 1 2.2 1.5c-.5.2-.7.6-.7 1.1M8 11h.01",
  view: "M4 2h6l3 3v9H4zM10 2v3h3M6 8h5M6 10.5h5",
  edit: "M3 13l1-3.5 6.5-6.5 2.5 2.5L6.5 12ZM9.5 4l2.5 2.5",
  copy: "M5.5 5.5h8v8h-8zM3 11V3h8",
  move: "M2 8h8M7 5l3 3-3 3M11 3h3v10h-3",
  mkdir: "M1.5 4.5h4l1.5 1.5h7.5v7h-13zM9.5 8.5v3M8 10h3",
  delete: "M3 4.5h10M6 4.5V3h4v1.5M4.5 4.5l.7 8.5h5.6l.7-8.5",
  rename: "M2.5 5h7v6h-7zM12 3v10M10.5 3h3M10.5 13h3",
  newfile: "M4 2h6l3 3v9H4zM10 2v3h3M8.5 8v4M6.5 10h4",
  brief: "M2 4h3M2 8h3M2 12h3M6.5 4h3M6.5 8h3M6.5 12h3M11 4h3M11 8h3M11 12h3",
  full: "M2 4h6.5M10.5 4H14M2 8h6.5M10.5 8H14M2 12h6.5M10.5 12H14",
  tree: "M3.5 2.5v9.5h3.5M3.5 6.5h3.5M8 5h6v3H8zM8 10.5h6v3H8z",
  quickview: "M1.5 2.5h13v11h-13zM4 8s1.6-2.5 4-2.5S12 8 12 8s-1.6 2.5-4 2.5S4 8 4 8ZM8 7.3v1.4",
  spacemap: "M1.5 2.5h13v11h-13zM8.5 2.5v11M8.5 8h6M11.5 8v5.5M1.5 9.5h7M5 9.5v4",
  pack: "M2.5 7h11v6.5h-11zM2.5 7l1.5-2.5h8L13.5 7M8 1.5V6M6 4l2 2 2-2",
  unpack: "M2.5 7h11v6.5h-11zM2.5 7l1.5-2.5h8L13.5 7M8 6V1.5M6 3.5l2-2 2 2",
  search: "M4.5 8.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5ZM11.5 8.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5ZM7 11h2M2.5 9.5 4 3h2.3l.7 6M13.5 9.5 12 3H9.7L9 9",
  multirename: "M2 3.5h7v3H2zM2 9.5h7v3H2zM12.5 2.5v11M11 2.5h3M11 13.5h3",
  branch: "M3.5 2v12M3.5 5h4M3.5 11h4M8.5 3.5h5v3h-5zM8.5 9.5h5v3h-5z",
  cdtree: "M2.5 3h4M4 3v9h3.5M4 7.5h3.5M8.5 6h5v3h-5zM8.5 10.5h5v3h-5z",
  attributes: "M2.5 3.5h11v9h-11zM4.5 6.5h1.5M4.5 9.5h1.5M7.5 6.5h4M7.5 9.5h4",
  properties: "M3 2.5h10v11H3zM5.5 5.5h5M5.5 8h5M5.5 10.5h3",
  comparefiles: "M2 2.5h5v11H2zM9 2.5h5v11H9zM3.5 5h2M10.5 5h2M3.5 7.5h2M10.5 7.5h2M3.5 10h2M10.5 10h1",
  sync: "M3 6a5 5 0 0 1 9-2M12 2v2.5H9.5M13 10a5 5 0 0 1-9 2M4 14v-2.5h2.5",
  // Any other command on a bar: a plain dot in a box (the title says what it does).
  generic: "M2.5 2.5h11v11h-11zM8 7v2",
  options: "M8 5.6a2.4 2.4 0 1 1 0 4.8 2.4 2.4 0 0 1 0-4.8ZM8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4",
};

const NS = "http://www.w3.org/2000/svg";

/** An <svg> for `name`, or null if there is no such icon. */
export function icon(name) {
  const d = PATHS[name];
  if (!d) return null;
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(NS, "path");
  path.setAttribute("d", d);
  path.setAttribute("fill", "none");
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("stroke-width", "1.3");
  path.setAttribute("stroke-linecap", "round");
  path.setAttribute("stroke-linejoin", "round");
  svg.append(path);
  return svg;
}

// ---------- File-list icons ----------
// Each row gets one empty <span class="fi KIND">; the picture is a CSS background (styles.css,
// "File-list icons"), so a folder with thousands of files costs no extra DOM or disk access.

const KINDS = {
  exe: "exe com bat cmd msi scr pif lnk appx msix",
  archive: "zip 7z rar tar gz tgz bz2 tbz tbz2 xz txz zst lz lzma cab arj lzh lha ace uc2 iso jar",
  image: "png jpg jpeg jpe gif bmp dib webp svg ico tif tiff heic heif avif psd raw cr2 nef dng",
  text: "txt md markdown log csv tsv json jsonc xml yaml yml toml ini cfg conf inf reg nfo diz rtf " +
    "rs js mjs cjs ts tsx jsx vue html htm xhtml css scss sass less py rb go java kt kts c h cc cpp cxx hpp hh " +
    "cs fs vb swift m mm php pl pm lua sql sh bash zsh fish ps1 psm1 psd1 bas asm gradle cmake make mk dockerfile",
};
const KIND_OF_EXT = new Map();
for (const [kind, exts] of Object.entries(KINDS)) for (const ext of exts.split(" ")) KIND_OF_EXT.set(ext, kind);

/**
 * Icon kind for a file-list entry: "up" (the .. entry), "folder", "exe", "archive", "image",
 * "text" (text and source code) or "file".
 */
export function fileKind(it) {
  if (it.up) return "up";
  if (it.isDir) return "folder";
  return KIND_OF_EXT.get(it.ext.toLowerCase()) ?? "file";
}