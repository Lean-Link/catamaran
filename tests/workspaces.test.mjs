// Tests for src/workspaces.js: the list of saved working states.
import test from "node:test";
import assert from "node:assert/strict";
import { MAX_NAME, MAX_WORKSPACES, cleanName, deleteWorkspace, describe, indexOfWorkspace, keyOf, moveWorkspace, panelsOf, readWorkspaces, renameWorkspace, saveWorkspace, takeSnapshot } from "../src/workspaces.js";

/** What main.js's snapshotPanels leaves in settings.panels. */
const panels = () => ({
  left: {
    path: "C:\\Projects\\catamaran", sort: { by: "name", desc: false }, mask: "*.*", history: ["C:\\", "C:\\Projects"],
    tabs: [
      { path: "C:\\Projects\\catamaran", sort: { by: "name", desc: false }, mask: "*.*", back: ["C:\\"], cursor: "README.md" },
      { path: "C:\\Temp", sort: { by: "size", desc: true }, mask: "*.log", back: [], cursor: null, locked: true },
      { path: "D:\\Media", sort: { by: "time", desc: true }, mask: "*.*", back: [], cursor: undefined },
    ],
    tabIndex: 1, view: "brief", columnSet: undefined, viewMode: "",
  },
  right: { path: "D:\\Media\\Photos", sort: { by: "ext", desc: false }, mask: "*.jpg", history: [], tabs: [{ path: "D:\\Media\\Photos", sort: { by: "ext", desc: false }, mask: "*.jpg", back: [], cursor: "IMG_0001.jpg" }], tabIndex: 0, view: "thumbs", viewMode: "Pictures" },
});

test("a snapshot is saved and comes back as it was", () => {
  const snap = takeSnapshot(panels(), "right");
  const { list } = saveWorkspace([], "  Work   on docs ", snap);
  assert.equal(list.length, 1);
  assert.equal(list[0].name, "Work on docs");
  assert.equal(list[0].activeSide, "right");
  // What goes back into settings.panels: every tab with its folder, sort, filter, lock and cursor.
  const back = panelsOf(list[0]);
  assert.equal(back.left.tabs.length, 3);
  assert.deepEqual(back.left.tabs[1], { path: "C:\\Temp", sort: { by: "size", desc: true }, mask: "*.log", back: [], locked: true });
  assert.equal(back.left.tabs[0].cursor, "README.md");
  assert.equal(back.left.tabIndex, 1);
  assert.equal(back.left.view, "brief");
  assert.deepEqual(back.right, { path: "D:\\Media\\Photos", sort: { by: "ext", desc: false }, mask: "*.jpg", history: [], tabs: [{ path: "D:\\Media\\Photos", sort: { by: "ext", desc: false }, mask: "*.jpg", back: [], cursor: "IMG_0001.jpg" }], tabIndex: 0, view: "thumbs", viewMode: "Pictures" });
  // Through the settings file (JSON here) and back: the same.
  const reread = readWorkspaces(JSON.parse(JSON.stringify(list)));
  assert.deepEqual(reread, list);
  assert.deepEqual(panelsOf(reread[0]), back);
});

test("nothing that a settings file can't hold is stored", () => {
  const snap = takeSnapshot(panels(), "left");
  const json = JSON.stringify(snap);
  assert.ok(!json.includes("null"), "no null: TOML has none");
  assert.ok(!("cursor" in snap.panels.left.tabs[1]) && !("cursor" in snap.panels.left.tabs[2]) && !("columnSet" in snap.panels.left));
});

test("the saved state is a copy: later changes to the panels don't reach it", () => {
  const live = panels();
  const { list } = saveWorkspace([], "A", takeSnapshot(live, "left"));
  live.left.tabs[0].path = "X:\\changed";
  live.left.tabs.push({ path: "X:\\more" });
  assert.equal(list[0].panels.left.tabs[0].path, "C:\\Projects\\catamaran");
  assert.equal(list[0].panels.left.tabs.length, 3);
  const back = panelsOf(list[0]);
  back.left.tabs[0].path = "Y:\\changed";
  assert.equal(list[0].panels.left.tabs[0].path, "C:\\Projects\\catamaran", "nor do changes after putting it back");
});

test("saving under a name that exists replaces it and keeps its place", () => {
  const a = takeSnapshot(panels(), "left");
  let list = saveWorkspace([], "One", a).list;
  list = saveWorkspace(list, "Two", a).list;
  const changed = panels();
  changed.left.path = "E:\\";
  list = saveWorkspace(list, "one", takeSnapshot(changed, "right")).list;
  assert.deepEqual(list.map((w) => w.name), ["one", "Two"]);
  assert.equal(list[0].panels.left.path, "E:\\");
  assert.equal(list[0].activeSide, "right");
  assert.equal(indexOfWorkspace(list, "TWO"), 1);
  assert.equal(indexOfWorkspace(list, "three"), -1);
});

test("names: needed, trimmed, cut, unique", () => {
  const snap = takeSnapshot(panels(), "left");
  assert.match(saveWorkspace([], "   ", snap).error, /needs a name/);
  assert.match(saveWorkspace([], "A", { panels: {} }).error, /nothing to save/);
  assert.equal(cleanName("x".repeat(100)).length, MAX_NAME);
  const list = saveWorkspace(saveWorkspace([], "A", snap).list, "B", snap).list;
  assert.match(renameWorkspace(list, 1, "a").error, /already is a workspace called "A"/);
  assert.match(renameWorkspace(list, 1, "").error, /needs a name/);
  assert.match(renameWorkspace(list, 5, "X").error, /No such/);
  assert.deepEqual(renameWorkspace(list, 1, " Bee ").list.map((w) => w.name), ["A", "Bee"]);
  assert.deepEqual(renameWorkspace(list, 0, "a").list.map((w) => w.name), ["a", "B"], "its own name in another case is fine");
  assert.equal(renameWorkspace(list, 1, "Bee").list[1].panels.left.tabs.length, 3, "a rename keeps the state");
});

test("delete, move and the keys of the first nine", () => {
  const snap = takeSnapshot(panels(), "left");
  let list = [];
  for (const n of ["A", "B", "C"]) list = saveWorkspace(list, n, snap).list;
  assert.deepEqual(deleteWorkspace(list, 1).map((w) => w.name), ["A", "C"]);
  assert.deepEqual(moveWorkspace(list, 2, -1).map((w) => w.name), ["A", "C", "B"]);
  assert.deepEqual(moveWorkspace(list, 0, -1), list);
  assert.deepEqual(moveWorkspace(list, 2, 1), list);
  assert.deepEqual([keyOf(0), keyOf(8), keyOf(9), keyOf(-1)], ["Ctrl+Alt+1", "Ctrl+Alt+9", "", ""]);
  let full = [];
  for (let i = 0; i < MAX_WORKSPACES; i++) full = saveWorkspace(full, `W${i}`, snap).list;
  assert.match(saveWorkspace(full, "one more", snap).error, /at most 30/);
  assert.equal(saveWorkspace(full, "w3", snap).list.length, MAX_WORKSPACES, "replacing one is still possible");
});

test("a damaged settings file gives a clean list", () => {
  const good = { name: "Good", activeSide: "right", panels: panels() };
  const list = readWorkspaces([
    good, null, "text", { name: "", panels: panels() }, { name: "No panels" }, { name: "Empty", panels: {} },
    { name: "good", panels: panels() }, { name: "Odd side", activeSide: "middle", panels: { left: { path: "C:\\" }, right: { path: "" } } },
  ]);
  assert.deepEqual(list.map((w) => w.name), ["Good", "Odd side"]);
  assert.equal(list[1].activeSide, "left");
  assert.deepEqual(Object.keys(list[1].panels), ["left"]);
  assert.deepEqual(readWorkspaces(undefined), []);
  assert.deepEqual(readWorkspaces({ not: "a list" }), []);
});

test("one line on what a workspace holds", () => {
  const { list } = saveWorkspace([], "A", takeSnapshot(panels(), "left"));
  assert.equal(describe(list[0]), "Temp (3 tabs)  |  Photos");
  assert.equal(describe({ panels: { left: { path: "C:\\" } } }), "C:  |  –");
});
