import test from "node:test";
import assert from "node:assert/strict";
import { COMPUTER, NET, isPlace, placeListing, placeTitle } from "../src/places.js";

test("which paths are places", () => {
  for (const p of [COMPUTER, NET, "\\\\srv", "\\\\srv\\"]) assert.ok(isPlace(p), p);
  for (const p of ["C:\\", "\\\\srv\\share", "\\\\?\\C:\\", "", null]) assert.ok(!isPlace(p), String(p));
  assert.equal(placeTitle("\\\\srv\\"), "\\\\srv");
});

test("their listings lead on to real folders", async () => {
  const app = {
    drives: () => [{ root: "C:\\", label: "System" }],
    call: async (cmd, args) => (cmd === "net_computers" ? [{ name: "Srv", path: "\\\\SRV" }] : [{ name: "x", path: `${args.server}\\docs` }]),
  };
  const drives = await placeListing(COMPUTER, app);
  assert.deepEqual([drives.parent, drives.entries[0].name, drives.entries[0].path], [null, "C:", "C:\\"]);
  assert.deepEqual((await placeListing(NET, app)).entries.map((e) => [e.name, e.path]), [["SRV", "\\\\SRV"]]);
  const srv = await placeListing("\\\\SRV\\", app);
  assert.deepEqual([srv.path, srv.parent, srv.entries[0].name, srv.entries[0].path], ["\\\\SRV", NET, "docs", "\\\\SRV\\docs"]);
});
