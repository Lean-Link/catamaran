// Commands > Search in Separate Process: the Search dialog (finder.js) in a window of its own, so
// a long search goes on while the panels are used. Go to file and Feed to listbox act on the main
// window; it also keeps the saved searches, so only one window writes the settings.

import { localize } from "./i18n.js";
import { demoInvoke, demoListen } from "./demo-data.js";
import { openSearch } from "./finder.js";
import { cleanSearches } from "./searchform.js";

const DEMO = !window.__TAURI__;
const call = DEMO ? demoInvoke : window.__TAURI__.core.invoke;
const { listen, emitTo } = DEMO ? { listen: demoListen, emitTo: async () => {} } : window.__TAURI__.event;
const win = DEMO ? { close: async () => {} } : window.__TAURI__.window.getCurrentWindow();

const start = (await call(DEMO ? "home_dir" : "viewer_window_file")) ?? {};
let saved = cleanSearches(start.searches);

// The theme and colours chosen in the main window (theme-boot.js covers the first frame).
window.addEventListener("storage", (e) => {
  if (e.key === "catamaran.bootTheme" || e.key === "catamaran.bootColors") location.reload();
});

openSearch({
  call, listen,
  start: DEMO ? start : start.folder,
  searches: {
    list: () => saved,
    set: (list) => {
      saved = list;
      emitTo("main", "search-saved", { searches: list });
    },
  },
  onGoTo: (hit) => emitTo("main", "search-goto", { hit }),
  onFeed: (root, hits, title) => emitTo("main", "search-feed", { root, hits, title }),
  ownWindow: { close: () => win.close() },
  firstId: 100_000 + Math.floor(Math.random() * 4_000_000_000),
});
localize(document.body);
