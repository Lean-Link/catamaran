//! A little S3 store for the tests, on 127.0.0.1 only, that keeps everything in memory. Access
//! key "key", secret key "secret". It works the signature of every request out again from what
//! came over the wire, as a real store does, and can misbehave on demand.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const KEY: &str = "key";
pub const SECRET: &str = "secret";

#[derive(Clone)]
pub struct Manner {
    /// The region that requests must be signed for.
    pub region: &'static str,
    /// Refuses the list of buckets, as a key that may use one bucket only gets it.
    pub one_bucket: bool,
    /// Says "SlowDown" to so many uploads of parts before it takes one.
    pub busy: u32,
    /// Breaks the first download off after so many bytes.
    pub break_after: Option<u64>,
    /// The most names in one answer to a list.
    pub page: usize,
    /// Speaks TLS, with this certificate.
    pub tls: Option<Arc<rustls::ServerConfig>>,
}

impl Default for Manner {
    fn default() -> Self {
        Self { region: "us-east-1", one_bucket: false, busy: 0, break_after: None, page: 1000, tls: None }
    }
}

#[derive(Default)]
pub struct Store {
    /// Bucket, then name.
    pub buckets: BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    /// The parts of the uploads that aren't finished.
    pub uploads: HashMap<String, BTreeMap<u32, Vec<u8>>>,
}

pub struct S3d {
    pub port: u16,
    pub store: Arc<Mutex<Store>>,
    /// Every request: `GET /photos?list-type=2&… [bytes=5-]`.
    pub seen: Arc<Mutex<Vec<String>>>,
    /// Requests whose signature wasn't right.
    pub unsigned: Arc<AtomicU32>,
}

impl S3d {
    /// Starts it with these files: `("bucket/name", bytes)`; `("bucket/", [])` for an empty bucket.
    pub fn start(files: &[(&str, &[u8])], manner: Manner) -> Self {
        let mut store = Store::default();
        for (path, bytes) in files {
            let (bucket, key) = path.split_once('/').unwrap();
            let b = store.buckets.entry(bucket.to_string()).or_default();
            if !key.is_empty() {
                b.insert(key.to_string(), bytes.to_vec());
            }
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let store = Arc::new(Mutex::new(store));
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let unsigned = Arc::new(AtomicU32::new(0));
        let all = Arc::new(All {
            manner: manner.clone(),
            store: store.clone(),
            seen: seen.clone(),
            unsigned: unsigned.clone(),
            busy: AtomicU32::new(manner.busy),
            left: AtomicU64::new(manner.break_after.unwrap_or(u64::MAX)),
            next: AtomicU32::new(1),
        });
        std::thread::spawn(move || {
            for tcp in listener.incoming().flatten() {
                let all = all.clone();
                std::thread::spawn(move || match all.manner.tls.clone() {
                    Some(config) => {
                        let Ok(conn) = rustls::ServerConnection::new(config) else { return };
                        all.serve(rustls::StreamOwned::new(conn, tcp.try_clone().unwrap()), &tcp);
                    }
                    None => all.serve(tcp.try_clone().unwrap(), &tcp),
                });
            }
        });
        Self { port, store, seen, unsigned }
    }

    pub fn saw(&self, start: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|c| c.starts_with(start)).count()
    }

    /// The names in a bucket.
    pub fn names(&self, bucket: &str) -> Vec<String> {
        self.store.lock().unwrap().buckets.get(bucket).map(|b| b.keys().cloned().collect()).unwrap_or_default()
    }

    pub fn file(&self, bucket: &str, key: &str) -> Option<Vec<u8>> {
        self.store.lock().unwrap().buckets.get(bucket)?.get(key).cloned()
    }
}

struct All {
    manner: Manner,
    store: Arc<Mutex<Store>>,
    seen: Arc<Mutex<Vec<String>>>,
    unsigned: Arc<AtomicU32>,
    busy: AtomicU32,
    left: AtomicU64,
    next: AtomicU32,
}

struct Request {
    method: String,
    /// As it came, still encoded.
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    fn param(&self, name: &str) -> Option<String> {
        self.query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| decode(v))
    }
}

/// What goes back: the status, more headers, the body.
struct Reply(u16, Vec<(&'static str, String)>, Vec<u8>);

fn xml(status: u16, text: String) -> Reply {
    Reply(status, vec![("content-type", "application/xml".into())], format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{text}").into_bytes())
}

fn error(status: u16, code: &str, message: &str) -> Reply {
    xml(status, format!("<Error><Code>{code}</Code><Message>{message}</Message></Error>"))
}

impl All {
    fn serve(&self, mut wire: impl Read + Write, tcp: &TcpStream) {
        let mut buf = Vec::new();
        while let Some(request) = read_request(&mut wire, &mut buf) {
            let range = request.headers.get("range").map(|r| format!(" [{r}]")).unwrap_or_default();
            let query = if request.query.is_empty() { String::new() } else { format!("?{}", request.query) };
            self.seen.lock().unwrap().push(format!("{} {}{query}{range}", request.method, request.path));
            let Reply(status, headers, body) = self.signed(&request).unwrap_or_else(|| self.answer(&request));
            let mut head = format!("HTTP/1.1 {status} x\r\nx-amz-request-id: test\r\n");
            for (name, value) in &headers {
                head += &format!("{name}: {value}\r\n");
            }
            if !headers.iter().any(|(n, _)| *n == "content-length") {
                head += &format!("content-length: {}\r\n", body.len());
            }
            head += "\r\n";
            let mut body = if request.method == "HEAD" { Vec::new() } else { body };
            // A download that breaks off, once: less than promised, and the connection is gone.
            let cut = request.method == "GET" && status / 100 == 2 && self.left.load(Ordering::SeqCst) < body.len() as u64;
            if cut {
                body.truncate(self.left.swap(u64::MAX, Ordering::SeqCst) as usize);
            }
            if wire.write_all(head.as_bytes()).and_then(|()| wire.write_all(&body)).and_then(|()| wire.flush()).is_err() || cut {
                let _ = tcp.shutdown(Shutdown::Both);
                return;
            }
        }
    }

    /// None if the request is signed as it must be; otherwise the refusal.
    fn signed(&self, r: &Request) -> Option<Reply> {
        let refuse = |code: &str, message: &str| {
            self.unsigned.fetch_add(1, Ordering::SeqCst);
            Some(error(403, code, message))
        };
        let Some(auth) = r.headers.get("authorization").and_then(|a| a.strip_prefix("AWS4-HMAC-SHA256 ")) else { return refuse("AccessDenied", "Not signed.") };
        let part = |name: &str| auth.split(", ").find_map(|p| p.strip_prefix(name)).unwrap_or_default();
        let (credential, names, signature) = (part("Credential="), part("SignedHeaders="), part("Signature="));
        let scope: Vec<&str> = credential.split('/').collect();
        let [key, day, region, "s3", "aws4_request"] = scope.as_slice() else { return refuse("AuthorizationHeaderMalformed", "The scope is wrong.") };
        if *key != KEY {
            return refuse("InvalidAccessKeyId", "The AWS Access Key Id you provided does not exist in our records.");
        }
        if *region != self.manner.region {
            return Some(xml(400, format!("<Error><Code>AuthorizationHeaderMalformed</Code><Message>The region is wrong.</Message><Region>{}</Region></Error>", self.manner.region)));
        }
        let header = |name: &str| r.headers.get(name).map(|v| v.trim()).unwrap_or_default();
        let hash = header("x-amz-content-sha256");
        if hash != hex(ring::digest::digest(&ring::digest::SHA256, &r.body).as_ref()) {
            return refuse("XAmzContentSHA256Mismatch", "The body isn't the one that was signed.");
        }
        for must in ["host", "x-amz-content-sha256", "x-amz-date"] {
            if !names.split(';').any(|n| n == must) {
                return refuse("AccessDenied", "A header that must be signed isn't.");
            }
        }
        let mut query: Vec<&str> = r.query.split('&').filter(|p| !p.is_empty()).collect();
        query.sort();
        let lines: String = names.split(';').map(|n| format!("{n}:{}\n", header(n))).collect();
        let request = format!("{}\n{}\n{}\n{lines}\n{names}\n{hash}", r.method, r.path, query.join("&"));
        let to_sign = format!("AWS4-HMAC-SHA256\n{}\n{day}/{region}/s3/aws4_request\n{}", header("x-amz-date"), hex(ring::digest::digest(&ring::digest::SHA256, request.as_bytes()).as_ref()));
        let mut k = hmac(format!("AWS4{SECRET}").as_bytes(), day.as_bytes());
        for step in [region, "s3", "aws4_request"] {
            k = hmac(&k, step.as_bytes());
        }
        if hex(&hmac(&k, to_sign.as_bytes())) != signature {
            return refuse("SignatureDoesNotMatch", "The request signature we calculated does not match the signature you provided.");
        }
        None
    }

    fn answer(&self, r: &Request) -> Reply {
        let path = decode(&r.path);
        let (bucket, key) = path.trim_start_matches('/').split_once('/').unwrap_or((path.trim_start_matches('/'), ""));
        let mut store = self.store.lock().unwrap();
        let store = &mut *store;
        if bucket.is_empty() {
            if self.manner.one_bucket {
                return error(403, "AccessDenied", "Access Denied.");
            }
            let all: String = store.buckets.keys().map(|b| format!("<Bucket><Name>{b}</Name><CreationDate>2026-11-30T08:00:00.000Z</CreationDate></Bucket>")).collect();
            return xml(200, format!("<ListAllMyBucketsResult><Owner><ID>1</ID><DisplayName>me</DisplayName></Owner><Buckets>{all}</Buckets></ListAllMyBucketsResult>"));
        }
        if r.method == "PUT" && key.is_empty() {
            if store.buckets.contains_key(bucket) {
                return error(409, "BucketAlreadyOwnedByYou", "Your previous request to create the named bucket succeeded and you already own it.");
            }
            if bucket.len() < 3 || !bucket.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.') {
                return error(400, "InvalidBucketName", "The specified bucket is not valid.");
            }
            store.buckets.insert(bucket.to_string(), BTreeMap::new());
            return Reply(200, Vec::new(), Vec::new());
        }
        let Some(files) = store.buckets.get_mut(bucket) else { return error(404, "NoSuchBucket", "The specified bucket does not exist.") };
        if r.method == "DELETE" && key.is_empty() {
            if !files.is_empty() {
                return error(409, "BucketNotEmpty", "The bucket you tried to delete is not empty.");
            }
            store.buckets.remove(bucket);
            return Reply(204, Vec::new(), Vec::new());
        }
        let upload = r.param("uploadId");
        match (r.method.as_str(), key.is_empty()) {
            ("GET", true) => {
                let (prefix, delimiter) = (r.param("prefix").unwrap_or_default(), r.param("delimiter").unwrap_or_default());
                // Every entry of the answer in order: a file, or what files have in common up to the delimiter.
                let mut entries: Vec<(bool, String)> = Vec::new();
                for name in files.keys().filter(|k| k.starts_with(&prefix)) {
                    let rest = &name[prefix.len()..];
                    let entry = match rest.find(&delimiter).filter(|_| !delimiter.is_empty()) {
                        Some(at) => (true, format!("{prefix}{}", &rest[..at + delimiter.len()])),
                        None => (false, name.clone()),
                    };
                    if entries.last() != Some(&entry) {
                        entries.push(entry);
                    }
                }
                let from: usize = r.param("continuation-token").and_then(|t| t.parse().ok()).unwrap_or(0);
                let most = r.param("max-keys").and_then(|m| m.parse().ok()).unwrap_or(1000).min(self.manner.page);
                let to = (from + most).min(entries.len());
                let mut text = format!("<ListBucketResult><Name>{bucket}</Name><Prefix>{}</Prefix><KeyCount>{}</KeyCount><IsTruncated>{}</IsTruncated>", in_list(&prefix), to - from, to < entries.len());
                if to < entries.len() {
                    text += &format!("<NextContinuationToken>{to}</NextContinuationToken>");
                }
                for (folder, name) in &entries[from..to] {
                    text += &if *folder {
                        format!("<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>", in_list(name))
                    } else {
                        format!("<Contents><Key>{}</Key><LastModified>2026-12-01T10:00:00.000Z</LastModified><ETag>&quot;e&quot;</ETag><Size>{}</Size><StorageClass>STANDARD</StorageClass></Contents>", in_list(name), files[name].len())
                    };
                }
                xml(200, text + "</ListBucketResult>")
            }
            ("HEAD", false) => match files.get(key) {
                Some(f) => Reply(200, vec![("content-length", f.len().to_string())], Vec::new()),
                None => Reply(404, Vec::new(), Vec::new()),
            },
            ("GET", false) => {
                let Some(f) = files.get(key) else { return error(404, "NoSuchKey", "The specified key does not exist.") };
                match r.headers.get("range").and_then(|v| v.strip_prefix("bytes=")).and_then(|v| v.strip_suffix('-')).and_then(|v| v.parse::<usize>().ok()) {
                    Some(from) if from >= f.len() => error(416, "InvalidRange", "The requested range is not satisfiable"),
                    Some(from) => Reply(206, vec![("content-range", format!("bytes {from}-{}/{}", f.len() - 1, f.len()))], f[from..].to_vec()),
                    None => Reply(200, Vec::new(), f.clone()),
                }
            }
            ("PUT", false) if upload.is_some() => {
                let busy = self.busy.load(Ordering::SeqCst);
                if busy > 0 {
                    self.busy.store(busy - 1, Ordering::SeqCst);
                    return error(503, "SlowDown", "Please reduce your request rate.");
                }
                let Some(parts) = store.uploads.get_mut(&upload.unwrap()) else { return error(404, "NoSuchUpload", "The specified upload does not exist.") };
                let number: u32 = r.param("partNumber").and_then(|n| n.parse().ok()).unwrap_or(0);
                parts.insert(number, r.body.clone());
                Reply(200, vec![("etag", format!("\"part-{number}\""))], Vec::new())
            }
            ("PUT", false) => match r.headers.get("x-amz-copy-source") {
                Some(source) => {
                    let source = decode(source);
                    let (from_bucket, from_key) = source.trim_start_matches('/').split_once('/').unwrap_or_default();
                    let Some(bytes) = store.buckets.get(from_bucket).and_then(|b| b.get(from_key)).cloned() else { return error(404, "NoSuchKey", "The specified key does not exist.") };
                    store.buckets.get_mut(bucket).unwrap().insert(key.to_string(), bytes);
                    xml(200, "<CopyObjectResult><LastModified>2026-12-01T10:00:00.000Z</LastModified><ETag>&quot;e&quot;</ETag></CopyObjectResult>".into())
                }
                None => {
                    files.insert(key.to_string(), r.body.clone());
                    Reply(200, vec![("etag", "\"e\"".into())], Vec::new())
                }
            },
            ("POST", false) if r.query.split('&').any(|p| p == "uploads=" || p == "uploads") => {
                let id = format!("upload-{}", self.next.fetch_add(1, Ordering::SeqCst));
                store.uploads.insert(id.clone(), BTreeMap::new());
                xml(200, format!("<InitiateMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{}</Key><UploadId>{id}</UploadId></InitiateMultipartUploadResult>", in_xml(key)))
            }
            ("POST", false) if upload.is_some() => {
                let Some(parts) = store.uploads.remove(&upload.unwrap()) else { return error(404, "NoSuchUpload", "The specified upload does not exist.") };
                let named = String::from_utf8_lossy(&r.body).matches("<PartNumber>").count();
                let last = parts.len();
                if named != last || parts.keys().copied().ne(1..=last as u32) {
                    return error(400, "InvalidPart", "One or more of the specified parts could not be found.");
                }
                if parts.iter().any(|(n, p)| (*n as usize) < last && p.len() < 5 << 20) {
                    return error(400, "EntityTooSmall", "Your proposed upload is smaller than the minimum allowed size.");
                }
                store.buckets.get_mut(bucket).unwrap().insert(key.to_string(), parts.into_values().flatten().collect());
                xml(200, "<CompleteMultipartUploadResult><ETag>&quot;e-1&quot;</ETag></CompleteMultipartUploadResult>".into())
            }
            ("DELETE", false) if upload.is_some() => {
                store.uploads.remove(&upload.unwrap());
                Reply(204, Vec::new(), Vec::new())
            }
            ("DELETE", false) => {
                files.remove(key);
                Reply(204, Vec::new(), Vec::new())
            }
            _ => error(405, "MethodNotAllowed", "The specified method is not allowed against this resource."),
        }
    }
}

/// The next request of a connection; `buf` holds what came after the one before.
fn read_request(wire: &mut impl Read, buf: &mut Vec<u8>) -> Option<Request> {
    let end = loop {
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        let mut more = [0; 8192];
        match wire.read(&mut more) {
            Ok(n) if n > 0 => buf.extend_from_slice(&more[..n]),
            _ => return None,
        }
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    buf.drain(..end + 4);
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target) = (first.next()?.to_string(), first.next()?);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let headers: HashMap<String, String> = lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let length: usize = headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
    while buf.len() < length {
        let mut more = vec![0; 1 << 16];
        match wire.read(&mut more) {
            Ok(n) if n > 0 => buf.extend_from_slice(&more[..n]),
            _ => return None,
        }
    }
    let body = buf.drain(..length).collect();
    Some(Request { method, path: path.to_string(), query: query.to_string(), headers, body })
}

fn hmac(key: &[u8], text: &[u8]) -> Vec<u8> {
    ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key), text).as_ref().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `%41` is `A`.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        match text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()).filter(|_| bytes[i] == b'%') {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn in_xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A name as a list gives it with `encoding-type=url`: encoded, with "+" for a space.
fn in_list(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b' ' => "+".to_string(),
            b if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}
