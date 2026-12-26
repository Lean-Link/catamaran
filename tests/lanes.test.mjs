import test from "node:test";
import assert from "node:assert/strict";
import { clash, createLanes, transferPaths } from "../src/lanes.js";

test("operations clash when their files overlap", () => {
  assert.ok(clash(["C:\\a"], ["c:\\A\\"]));
  assert.ok(clash(["C:\\a\\b.txt"], ["C:\\a"]));
  assert.ok(clash(["C:\\a"], ["C:\\x", "C:/a/b/c.txt"]));
  assert.ok(!clash(["C:\\a"], ["C:\\ab", "D:\\a"]));
  assert.ok(clash(null, ["C:\\a"]), "unknown files: better wait");
  assert.ok(clash(["C:\\"], ["C:\\a"]));
});

test("two copies into one folder only clash over the same name", () => {
  const one = transferPaths(["C:\\x\\a.txt"], "D:\\t\\");
  assert.deepEqual(one, ["C:\\x\\a.txt", "D:\\t\\a.txt"]);
  assert.ok(!clash(one, transferPaths(["C:\\x\\b.txt"], "D:\\t")));
  assert.ok(clash(one, transferPaths(["C:\\y\\A.TXT"], "D:\\t")));
  assert.ok(clash(one, transferPaths(["C:\\y\\c.txt"], "D:\\t", "a.txt")));
});

test("a panel operation runs beside a background job, or waits and goes first", async () => {
  const lanes = createLanes();
  const job = { paths: ["C:\\big"] };
  assert.ok(lanes.startBack(job));
  const beside = await lanes.enter(["D:\\other"], () => assert.fail("no need to wait"));
  assert.ok(lanes.front);
  let waited = 0;
  const later = lanes.enter(["C:\\big\\file"], () => waited++);
  assert.equal(waited, 1);
  assert.ok(!lanes.startBack({ paths: ["E:\\"] }), "one job at a time");
  lanes.backDone();
  const ticket = await later;
  assert.ok(!lanes.startBack(job), "the panel operation has its files now");
  lanes.leave(ticket);
  assert.ok(lanes.startBack(job), "the other panel operation doesn't clash");
  lanes.leave(beside);
  assert.ok(!lanes.front);
});

test("giving up while waiting", async () => {
  const lanes = createLanes();
  lanes.startBack({ paths: null });
  let giveUp;
  const waiting = lanes.enter(["C:\\a"], (f) => { giveUp = f; });
  giveUp();
  assert.equal(await waiting, null);
  lanes.backDone();
  assert.ok(!lanes.front);
});
