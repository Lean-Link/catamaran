// Runs before the page is drawn (a plain script in <head>; the CSP allows no inline script), so
// a Light or Dark choice and the colours from Options > Color are on screen from the first
// frame instead of flashing the theme's defaults until settings.toml has loaded. main.js keeps
// these hints in step with the saved settings (applyTheme, applyColors in colors.js); without
// them the page follows the Windows setting with the theme's own colours.
try {
  const root = document.documentElement;
  const theme = localStorage.getItem("catamaran.bootTheme");
  if (theme === "light" || theme === "dark") root.dataset.theme = theme;
  const colors = JSON.parse(localStorage.getItem("catamaran.bootColors") ?? "null");
  if (colors && typeof colors.vars === "object") {
    for (const [token, value] of Object.entries(colors.vars)) {
      if (/^--[\w-]+$/.test(token) && typeof value === "string") root.style.setProperty(token, value);
    }
    for (const cls of colors.classes ?? []) if (cls === "cursor-windows" || cls === "cursor-frame" || cls === "inverted-selection") root.classList.add(cls);
  }
  // Options > Font (main.js applyFont): family, sizes, and the row and bar heights.
  const font = JSON.parse(localStorage.getItem("catamaran.bootFont") ?? "null");
  const FONT_TOKENS = ["--ui-font-family", "--ui-font-size", "--list-font", "--row-h", "--icon", "--bar-h", "--menubar-h", "--toolbar-h", "--drive-h"];
  if (font && typeof font === "object") {
    for (const token of FONT_TOKENS) {
      if (typeof font[token] === "string" && !/[;{}<>]/.test(font[token])) root.style.setProperty(token, font[token]);
    }
  }
} catch {
  // No storage or a damaged hint: the theme's defaults until the settings are loaded.
}
