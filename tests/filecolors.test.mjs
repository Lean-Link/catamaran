import test from "node:test";
import assert from "node:assert/strict";
import { cleanFileColors, fileColorizer } from "../src/filecolors.js";
import { driveBars, driveName } from "../src/drivebar.js";

test("the first rule that fits colours a file", () => {
  const rules = [{ masks: "*.zip; *.7z", light: "#F00", dark: "#ff8080" }, { masks: "read*", light: "#00ff00", dark: "none" }, { masks: "src\\ *.zip", light: "#111111", dark: "#222222" }];
  const color = fileColorizer({ on: true, rules });
  assert.equal(color("A.ZIP", false), "light-dark(#ff0000, #ff8080)");
  assert.equal(color("readme", false), "light-dark(#00ff00, #e6e8eb)");
  assert.equal(color("read.zip", false), "light-dark(#ff0000, #ff8080)");
  assert.equal(color("src", true), "light-dark(#111111, #222222)");
  assert.equal(color("a.zip", true), "");
  assert.equal(color("x.txt", false), "");
  assert.equal(fileColorizer({ on: false, rules })("a.zip", false), "");
  assert.equal(cleanFileColors([{ masks: " " }, null]).length, 0);
});

test("rules by extension only are remembered per extension", () => {
  const color = fileColorizer({ on: true, rules: [{ masks: "*.txt", light: "#000001", dark: "#000002" }, { masks: "*\\", light: "#000003", dark: "#000004" }] });
  assert.equal(color("a.txt", false), color("b.TXT", false));
  assert.equal(color("txt", false), "", "a name without a dot has no extension");
  assert.equal(color("any", true), "light-dark(#000003, #000004)");
});

test("drive bars and drive names", () => {
  assert.equal(driveName("C:\\"), "c");
  assert.equal(driveName("\\\\nas\\media\\"), "\\\\nas\\media");
  assert.deepEqual(driveBars({ driveButtons: false, driveButtons2: true }), []);
  assert.deepEqual(driveBars({ driveButtons: true }), ["both"]);
  assert.deepEqual(driveBars({ driveButtons: true, driveButtons2: true }), ["left", "right"]);
});
