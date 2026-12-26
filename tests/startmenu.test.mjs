import test from "node:test";
import assert from "node:assert/strict";
import { cleanEntries, customMenus, flattenMenus, parseTitle, titleOf, toMenu } from "../src/startmenu.js";

test("entries are cleaned: unknown fields go, a step in is one level", () => {
  assert.deepEqual(cleanEntries([{ title: " A ", depth: 4, x: 1 }, { command: "calc", depth: 3 }, null, { title: " " }, { sep: 1, depth: 9 }, { title: "B", depth: 9 }]), [
    { title: "A", depth: 0, command: "", dir: "", key: "" },
    { title: "calc", depth: 1, command: "calc", dir: "", key: "" },
    { sep: true, depth: 2 },
    { title: "B", depth: 2, command: "", dir: "", key: "" },
  ]);
  assert.deepEqual(cleanEntries("x"), []);
});

test("titles with an access letter", () => {
  assert.deepEqual(parseTitle("&Copy to C&&A"), { label: "Copy to C&A", mnemonic: "C" });
  assert.deepEqual(parseTitle("Plain"), { label: "Plain" });
  assert.equal(titleOf({ label: "A&B", mnemonic: "b" }), "A&&&B");
  assert.deepEqual(parseTitle(titleOf({ label: "A&B", mnemonic: "B" })), { label: "A&B", mnemonic: "B" });
});

test("a flat list becomes submenus", () => {
  const list = cleanEntries([{ title: "Tools" }, { title: "a", depth: 1 }, { sep: true, depth: 1 }, { title: "More", depth: 1 }, { title: "b", depth: 2 }, { title: "c" }]);
  const menu = toMenu(list, (e) => ({ label: e.title, run: 1 }));
  assert.deepEqual(menu, [
    { label: "Tools", run: undefined, items: [{ label: "a", run: 1 }, "-", { label: "More", run: undefined, items: [{ label: "b", run: 1 }] }] },
    { label: "c", run: 1 },
  ]);
});

const spec = () => [
  { label: "Files", mnemonic: "F", items: [{ label: "Pack…", run: 1 }, "-", { label: "Print", items: [{ label: "List", run: 2 }] }] },
  { label: "Show", items: () => [{ label: "Brief", run: 3 }, { label: "Modes", items: () => [{ label: "m", run: 4 }] }] },
  { label: "Start", fixed: true, items: () => [{ label: "mine", run: 5 }] },
];

test("the built-in menus as a list make the same menus again", () => {
  const { list } = flattenMenus(spec());
  assert.deepEqual(list.map((e) => (e.sep ? "-" : e.ref)), ["Files", "Files > Pack…", "-", "Files > Print", "Files > Print > List", "Show", "Show > Brief", "Show > Modes", "Start"]);
  const menus = customMenus(list, spec, () => null);
  assert.deepEqual(menus.map((m) => m.label), ["Files", "Show", "Start"]);
  assert.deepEqual(menus[0].items().map((i) => i.label ?? i), ["Pack…", "-", "Print"]);
  assert.deepEqual(menus[0].items()[2].items.map((i) => i.label), ["List"]);
  assert.equal(menus[1].items()[1].items()[0].label, "m");
  assert.deepEqual(menus[2].items().map((i) => i.label), ["mine"]);
});

test("a changed main menu: moved, renamed, own entries, gone ones", () => {
  const list = [{ ref: "Start" }, { title: "My &tools" }, { ref: "Files > Pack…", depth: 1, title: "Zi&p" }, { title: "calc", command: "calc", depth: 1 }, { ref: "Files > Nothing", depth: 1 }];
  const menus = customMenus(list, spec, (e) => ({ label: parseTitle(e.title).label, mnemonic: parseTitle(e.title).mnemonic, run: 9 }));
  assert.deepEqual(menus.map((m) => [m.label, m.mnemonic]), [["Start", "S"], ["My tools", "t"]]);
  assert.deepEqual(menus[1].items().map((i) => [i.label, i.mnemonic, i.run]), [["Zip", "p", 1], ["calc", undefined, 9]]);
  assert.equal(customMenus([], spec, () => null).length, 3);
  assert.equal(customMenus([{ ref: "gone" }], spec, () => null).length, 3);
});
