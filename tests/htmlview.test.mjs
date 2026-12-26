import test from "node:test";
import assert from "node:assert/strict";
import { charsetOf, linkTarget, pageSource } from "../src/htmlview.js";

const bytes = (...parts) => Uint8Array.from(parts.flatMap((p) => (typeof p === "string" ? [...new TextEncoder().encode(p)] : p)));

test("the page's charset", () => {
  assert.equal(charsetOf(bytes([0xef, 0xbb, 0xbf], "x")), "utf-8");
  assert.equal(charsetOf(bytes([0xff, 0xfe, 0x41, 0])), "utf-16le");
  assert.equal(charsetOf(bytes('<meta http-equiv="Content-Type" content="text/html; charset=ISO-8859-2">')), "iso-8859-2");
  assert.equal(charsetOf(bytes('<META CHARSET="nonsense-9">é')), "utf-8");
  assert.equal(charsetOf(bytes("caf", [0xe9])), "windows-1252");
});

test("our policy and base come first, after the doctype", () => {
  const out = pageSource('<!DOCTYPE html>\n<base href="http://evil.example/"><script>x()</script>', "http://dpimg.localhost/ab/");
  assert.ok(out.startsWith('<!DOCTYPE html><meta http-equiv="Content-Security-Policy"'));
  assert.ok(out.indexOf('<base href="http://dpimg.localhost/ab/">') < out.indexOf("evil.example"));
  const policy = /content="([^"]+)"/.exec(out)[1];
  assert.match(policy, /^default-src 'none';/);
  assert.doesNotMatch(policy, /script-src|\*/);
  assert.ok(pageSource("<p>x", "http://a/b/").startsWith("<meta"));
});

test("links stay in the page", () => {
  assert.deepEqual(linkTarget("#a%20b"), { place: "a b", address: "#a%20b" });
  assert.deepEqual(linkTarget("#100%"), { place: "100%", address: "#100%" });
  assert.deepEqual(linkTarget("https://example.org/#x"), { place: null, address: "https://example.org/#x" });
  assert.deepEqual(linkTarget(null), { place: null, address: "" });
});
