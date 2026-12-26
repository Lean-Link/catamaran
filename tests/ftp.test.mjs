import test from "node:test";
import assert from "node:assert/strict";
import * as ftp from "../src/ftp.js";

test("folders on a server as panel paths", () => {
  const p = ftp.ftpPath("My server", "/pub/a b/");
  assert.equal(p, "::ftp\\My server\\pub\\a b");
  assert.deepEqual(ftp.ftpParts(p), { name: "My server", dir: "/pub/a b" });
  assert.deepEqual(ftp.ftpParts(ftp.ftpPath("x")), { name: "x", dir: "/" });
  assert.equal(ftp.ftpShown(p), "ftp://My server/pub/a b");
  assert.equal(ftp.ftpParent(p), "::ftp\\My server\\pub");
  assert.equal(ftp.ftpParent("::ftp\\x\\pub"), "::ftp\\x");
  assert.equal(ftp.ftpParent("::ftp\\x"), null);
  assert.ok(ftp.isFtp(p) && !ftp.isFtp("C:\\") && !ftp.isFtp(null));
  assert.equal(ftp.ftpTyped("ftp://my SERVER/pub/x", ["My server"]), "::ftp\\My server\\pub\\x");
  assert.equal(ftp.ftpTyped("ftp://My server", ["My server"]), "::ftp\\My server");
  assert.equal(ftp.ftpTyped("ftp://other/x", ["My server"]), null);
  assert.equal(ftp.ftpTyped("C:\\x", ["My server"]), null);
});

test("addresses", () => {
  const a = (t) => ftp.parseAddress(t);
  assert.deepEqual(a("ftp.example.org"), { host: "ftp.example.org", port: 21, user: "", password: "", dir: "", tls: false });
  assert.deepEqual(a("ftpes://me%40x:p%3Aw@h:2121/pub/a%20b"), { host: "h", port: 2121, user: "me@x", password: "p:w", dir: "/pub/a b", tls: true });
  assert.equal(a("ftp://[::1]:2121/").host, "::1");
  for (const bad of ["", "a b", "http://x", "h:99999", null]) assert.equal(a(bad), null, String(bad));
});

test("connections from settings.toml are made usable", () => {
  const list = ftp.cleanConnections([
    { name: "a/b", host: "h", port: 2121, user: "me", password: "no", tls: true, savedPassword: true },
    { name: "A b", host: "h2:77" }, { host: "bare" }, { name: "none" }, 5,
  ]);
  assert.deepEqual(list.map((c) => [c.name, c.host, c.port]), [["a b", "h", 2121], ["A b (2)", "h2", 77], ["bare", "bare", 21]]);
  assert.ok(!("password" in list[0]) && list[0].tls && list[0].passive && !list[1].savedPassword);
  assert.deepEqual(ftp.cleanConnections(undefined), []);
});

test("what the client gets", () => {
  const [c] = ftp.cleanConnections([{ host: "ftp.example.org", user: "me" }]);
  const s = ftp.serverFor(c, { mode: "auto", textFiles: "*.txt; .HTM css *.*", portFrom: 1, portTo: 5, retries: 0, compress: true, log: true, logFile: "" }, "pw");
  assert.deepEqual([s.text, s.portFrom, s.portTo, s.retries, s.stall, s.compress, s.log, s.password], [["txt", "htm", "css"], 1024, 1024, 1, 30, true, "", "pw"]);
  assert.deepEqual(ftp.serverFor(c, { mode: "text" }).text, ["*"]);
  assert.deepEqual([ftp.serverFor(c, {}).text, ftp.serverFor(c, {}).log], [[], null]);
  for (const near of ["nas", "192.168.1.4", "10.0.0.1", "172.20.0.1", "::1"]) assert.ok(ftp.isNearby(near), near);
  for (const far of ["ftp.example.org", "172.32.0.1", "8.8.8.8"]) assert.ok(!ftp.isNearby(far), far);
});

test("download lists", () => {
  const { items, bad } = ftp.parseDownloadList("# mine\r\nftp://h/pub/a.txt\nftp://me@h:77/dir/ -> D:\\in\n\nhttp://x/y\nftp://h/\n");
  assert.deepEqual(items.map((i) => [i.host, i.port, i.user, i.path, i.isDir, i.target]), [["h", 21, "", "/pub/a.txt", false, ""], ["h", 77, "me", "/dir", true, "D:\\in"]]);
  assert.deepEqual(bad, ["http://x/y", "ftp://h/"]);
});
