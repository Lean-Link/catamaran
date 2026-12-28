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
  // A connection over SSH is shown, and typed, as sftp://
  ftp.noteProtocol("My Server", "sftp");
  assert.equal(ftp.ftpShown(p), "sftp://My server/pub/a b");
  assert.deepEqual([ftp.protocolOf("MY SERVER"), ftp.protocolOf("another")], ["sftp", "ftp"]);
  assert.equal(ftp.ftpTyped("sftp://my server/pub", ["My server"]), "::ftp\\My server\\pub");
  ftp.noteProtocol("My server", "ftp");
  assert.equal(ftp.ftpShown(p), "ftp://My server/pub/a b");
});

test("addresses", () => {
  const a = (t) => ftp.parseAddress(t);
  assert.deepEqual(a("ftp.example.org"), { protocol: "ftp", host: "ftp.example.org", port: 21, user: "", password: "", dir: "", tls: false });
  assert.deepEqual(a("ftpes://me%40x:p%3Aw@h:2121/pub/a%20b"), { protocol: "ftp", host: "h", port: 2121, user: "me@x", password: "p:w", dir: "/pub/a b", tls: true });
  assert.equal(a("ftp://[::1]:2121/").host, "::1");
  // SFTP: by its address, or because the connection says so; its port is 22.
  assert.deepEqual(a("sftp://ann@h/home/ann"), { protocol: "sftp", host: "h", port: 22, user: "ann", password: "", dir: "/home/ann", tls: false });
  assert.deepEqual([ftp.parseAddress("h", "sftp").port, ftp.parseAddress("h:2222", "sftp").port, ftp.parseAddress("h", "sftp").protocol], [22, 2222, "sftp"]);
  assert.deepEqual([ftp.parseAddress("ftp://h", "sftp").protocol, ftp.parseAddress("SFTP://h", "ftp").protocol, ftp.parseAddress("h", "other").protocol], ["ftp", "sftp", "ftp"]);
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
  // Connections from before SFTP are FTP; an SFTP one has a key file and nothing of FTP's TLS.
  assert.deepEqual([list[0].protocol, list[0].keyFile], ["ftp", ""]);
  const [s, f] = ftp.cleanConnections([{ name: "S", host: "h", protocol: "sftp", keyFile: " ~/.ssh/id_work ", tls: true, user: "ann" }, { name: "F", host: "h", keyFile: "x" }]);
  assert.deepEqual([s.protocol, s.port, s.keyFile, s.tls], ["sftp", 22, "~/.ssh/id_work", false]);
  assert.deepEqual([f.protocol, f.port, f.keyFile], ["ftp", 21, ""]);
  assert.deepEqual([ftp.whereShown(s), ftp.whereShown({ ...s, user: "", port: 2222 }), ftp.whereShown(f), ftp.whereShown({ ...f, user: "me", port: 2121 })], ["sftp://ann@h", "sftp://h:2222", "anonymous@h", "me@h:2121"]);
  assert.equal(ftp.ftpShown(ftp.ftpPath("S", "/x")), "sftp://S/x");
});

test("what the client gets", () => {
  const [c] = ftp.cleanConnections([{ host: "ftp.example.org", user: "me" }]);
  const s = ftp.serverFor(c, { mode: "auto", textFiles: "*.txt; .HTM css *.*", portFrom: 1, portTo: 5, retries: 0, compress: true, log: true, logFile: "" }, "pw");
  assert.deepEqual([s.text, s.portFrom, s.portTo, s.retries, s.stall, s.compress, s.log, s.password], [["txt", "htm", "css"], 1024, 1024, 1, 30, true, "", "pw"]);
  assert.deepEqual(ftp.serverFor(c, { mode: "text" }).text, ["*"]);
  assert.deepEqual([ftp.serverFor(c, {}).text, ftp.serverFor(c, {}).log], [[], null]);
  assert.deepEqual([s.protocol, s.keyFile], ["ftp", ""]);
  const [k] = ftp.cleanConnections([{ host: "sftp://ann@h", keyFile: "C:\\keys\\id" }]);
  assert.deepEqual([ftp.serverFor(k, {}).protocol, ftp.serverFor(k, {}).keyFile, ftp.serverFor(k, {}).port], ["sftp", "C:\\keys\\id", 22]);
  for (const near of ["nas", "192.168.1.4", "10.0.0.1", "172.20.0.1", "::1"]) assert.ok(ftp.isNearby(near), near);
  for (const far of ["ftp.example.org", "172.32.0.1", "8.8.8.8"]) assert.ok(!ftp.isNearby(far), far);
});

test("download lists", () => {
  const { items, bad } = ftp.parseDownloadList("# mine\r\nftp://h/pub/a.txt\nftp://me@h:77/dir/ -> D:\\in\n\nhttp://x/y\nftp://h/\n");
  assert.deepEqual(items.map((i) => [i.host, i.port, i.user, i.path, i.isDir, i.target]), [["h", 21, "", "/pub/a.txt", false, ""], ["h", 77, "me", "/dir", true, "D:\\in"]]);
  assert.deepEqual(bad, ["http://x/y", "ftp://h/"]);
  const [over] = ftp.parseDownloadList("sftp://ann@h/home/ann/a.txt").items;
  assert.deepEqual([over.protocol, over.port, over.user, over.path], ["sftp", 22, "ann", "/home/ann/a.txt"]);
  const [stored] = ftp.parseDownloadList("s3://store.example/photos/2026/a b.jpg").items;
  assert.deepEqual([stored.protocol, stored.port, stored.path], ["s3", 443, "/photos/2026/a b.jpg"]);
});

test("S3 stores", () => {
  // An address: the user is the access key, the folder begins with the bucket.
  assert.deepEqual(ftp.parseAddress("s3://AKIDEXAMPLE@s3.eu-central-1.amazonaws.com/photos/2026"), { protocol: "s3", host: "s3.eu-central-1.amazonaws.com", port: 443, user: "AKIDEXAMPLE", password: "", dir: "/photos/2026", tls: false });
  assert.deepEqual([ftp.parseAddress("minio.lan:9000", "s3").port, ftp.parseAddress("minio.lan", "s3").protocol, ftp.parseAddress("S3://h").protocol, ftp.parseAddress("ftp://h", "s3").protocol], [9000, "s3", "s3", "ftp"]);
  assert.deepEqual([ftp.protocolNamed("s3"), ftp.protocolNamed("sftp"), ftp.protocolNamed("ftps"), ftp.protocolNamed(undefined)], ["s3", "sftp", "ftp", "ftp"]);
  // A saved one: over HTTPS unless it says otherwise, with a region, and none of FTP's or SSH's own settings.
  const [a, b, f] = ftp.cleanConnections([{ name: "Store", host: "s3.amazonaws.com", protocol: "s3", user: "AKID", region: " eu-west-1 ", keyFile: "x" }, { name: "Own", host: "minio.lan:9000", protocol: "s3", tls: false }, { name: "F", host: "h", region: "x" }]);
  assert.deepEqual([a.protocol, a.port, a.tls, a.region, a.keyFile], ["s3", 443, true, "eu-west-1", ""]);
  assert.deepEqual([b.port, b.tls, b.region, f.region, f.tls], [9000, false, "", "", false]);
  assert.deepEqual([ftp.whereShown(a), ftp.whereShown(b)], ["s3://s3.amazonaws.com", "s3://minio.lan:9000"]);
  const sent = ftp.serverFor(a, { mode: "text" }, "secret");
  assert.deepEqual([sent.protocol, sent.region, sent.user, sent.password, sent.tls, sent.port], ["s3", "eu-west-1", "AKID", "secret", true, 443]);
  assert.equal(ftp.serverFor(f, {}).region, "");
  // Shown and typed as s3://, and the name is free again for another protocol.
  assert.equal(ftp.ftpShown(ftp.ftpPath("Store", "/photos/2026")), "s3://Store/photos/2026");
  assert.equal(ftp.ftpTyped("s3://store/photos", ["Store"]), "::ftp\\Store\\photos");
  assert.equal(ftp.protocolOf("STORE"), "s3");
  ftp.noteProtocol("Store", "ftp");
  assert.equal(ftp.ftpShown(ftp.ftpPath("Store", "/x")), "ftp://Store/x");
});

test("a new master password", () => {
  assert.match(ftp.masterProblem("short", "short"), /at least 8/);
  assert.match(ftp.masterProblem("long enough", "long enoug"), /aren't the same/);
  assert.equal(ftp.masterProblem("long enough", "long enough"), "");
  assert.equal(ftp.masterProblem("pässwört", "pässwört"), "");
});
