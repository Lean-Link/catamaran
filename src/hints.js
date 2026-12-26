// Options > Display > Help texts: the whole name of a file whose name is cut off in the list, in
// a small window in the "hint" colours (Options > Color > Other colors).
import { el } from "./dialog.js";

const WAIT = 400; // ms the mouse rests on a name first

/** list: a panel's file list; on(): whether hints are wanted; textOf(row index) -> the full name. */
export function attachNameHints(list, { on, textOf }) {
  let timer = 0;
  let hint = null;
  let over = null;
  const hide = () => {
    clearTimeout(timer);
    hint?.remove();
    hint = over = null;
  };
  list.addEventListener("mouseover", (e) => {
    const name = e.target.closest?.(".row .name");
    if (name === over) return;
    hide();
    if (!name || !on() || e.buttons || name.scrollWidth <= name.clientWidth) return;
    over = name;
    timer = setTimeout(() => {
      if (!name.isConnected) return hide();
      const r = name.getBoundingClientRect();
      hint = el("div", { className: "hint", textContent: textOf(Number(name.closest(".row").dataset.i)) });
      hint.setAttribute("role", "tooltip");
      document.body.append(hint);
      hint.style.left = `${Math.max(4, Math.min(r.left, window.innerWidth - hint.offsetWidth - 4))}px`;
      hint.style.top = `${r.bottom + hint.offsetHeight + 4 > window.innerHeight ? r.top - hint.offsetHeight - 2 : r.bottom + 2}px`;
    }, WAIT);
  });
  for (const type of ["mouseleave", "mousedown", "wheel"]) list.addEventListener(type, hide, { passive: true });
  list.addEventListener("scroll", hide, { passive: true });
  document.addEventListener("keydown", hide, true);
}
