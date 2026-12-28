//! S3: Amazon's object store and the many that speak its protocol (MinIO, Cloudflare R2,
//! Backblaze B2, Wasabi, Hetzner…), shown as folders: the buckets at the top, and inside a
//! bucket the names cut at "/". Every call is one HTTP request, over TLS unless the connection
//! says otherwise, signed with the secret key (AWS Signature Version 4): the key itself never
//! travels.
//!
//! What such a store can't do stays out. A file can't be continued (an upload is there whole or
//! not at all, so a big one goes in parts that are each tried again), the dates are the store's
//! own, and a folder is only a name that others begin with.

use super::list::{self, Item};
use super::{Done, Fail, Server, NO_SUCH_FILE, REFUSED};
use crate::file_ops::{ErrorKind, OpError};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// The size of the parts a big upload goes in (the smallest that S3 takes is 5 MiB), and of the
/// biggest file that goes in one request.
const PART: usize = 8 << 20;
/// A part is sent again this often after a lost connection, before the upload gives up.
const PART_TRIES: u32 = 3;
/// S3 takes 10 000 parts: after every thousand they double, up to this.
const MAX_PART: usize = 1 << 30;
const MAX_ANSWER: u64 = 64 << 20;

type Answer = ureq::http::Response<ureq::Body>;

pub struct S3Client {
    server: Server,
    agent: ureq::Agent,
    /// Where a bucket is, once the store has said that it isn't where we asked ("" stands for
    /// the list of buckets).
    places: HashMap<String, Place>,
    /// S3's code for the last refusal ("NoSuchKey", "AccessDenied"…).
    code: String,
    log: Option<std::fs::File>,
}

/// An address of the store and the region that requests to it are signed for.
#[derive(Clone)]
struct Place {
    /// `https://host` or `https://host:port`.
    base: String,
    /// As the Host header has it.
    host: String,
    region: String,
}

/// One request. The names of `headers` are in small letters; those that begin with `x-amz-` are
/// signed.
struct Ask<'a> {
    method: &'a str,
    bucket: &'a str,
    key: &'a str,
    query: Vec<(&'a str, String)>,
    headers: Vec<(&'a str, String)>,
    body: &'a [u8],
}

impl<'a> Ask<'a> {
    fn new(method: &'a str, bucket: &'a str, key: &'a str) -> Self {
        Self { method, bucket, key, query: Vec::new(), headers: Vec::new(), body: &[] }
    }
    fn query(mut self, name: &'a str, value: impl Into<String>) -> Self {
        self.query.push((name, value.into()));
        self
    }
    fn header(mut self, name: &'a str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }
    fn body(mut self, body: &'a [u8]) -> Self {
        self.body = body;
        self
    }
}

impl S3Client {
    /// Checks the keys with the store. Nothing stays open: there is no connection to keep.
    pub fn connect(server: &Server) -> Done<Self> {
        if server.user.is_empty() || server.password.is_empty() {
            return Err(Fail::Local(OpError::new(ErrorKind::Password, "Type the access key and the secret key that the store gave you.")));
        }
        // As in ftp/stream.rs: rustls with `ring`, and the system's certificate store.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let stall = Duration::from_secs(server.stall.max(5));
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent("Catamaran")
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(stall))
            .timeout_per_write(Some(stall))
            .build()
            .new_agent();
        let log = server.log.as_ref().and_then(|p| std::fs::File::options().create(true).append(true).open(p).ok());
        let mut c = Self { server: server.clone(), agent, places: HashMap::new(), code: String::new(), log };
        // The list of buckets says whether the keys are right. A key that may use one bucket
        // only is refused that list, and is a good key all the same.
        match c.ask(&Ask::new("GET", "", ""), None) {
            Ok(_) => Ok(c),
            Err(Fail::Refused { .. }) if c.code == "AccessDenied" => Ok(c),
            Err(Fail::Refused { text, .. }) if c.code.is_empty() => {
                Err(Fail::Local(OpError::new(ErrorKind::Other, format!("{} doesn't answer as an S3 store does ({text}). Is the address the store's S3 address?", server.host))))
            }
            Err(e) => Err(e),
        }
    }

    pub fn set_hidden(&mut self, show: bool) {
        self.server.hidden = show;
    }

    pub fn home(&mut self) -> Done<String> {
        Ok("/".into())
    }

    /// The buckets, or what is in a folder of one: the names that go on after it, up to the
    /// next "/".
    pub fn list(&mut self, dir: &str, cancel: &AtomicBool) -> Done<Vec<Item>> {
        let (bucket, key) = split(dir);
        let mut items = Vec::new();
        if bucket.is_empty() {
            let xml = match self.text(&Ask::new("GET", "", ""), Some(cancel)) {
                Err(Fail::Refused { .. }) if self.code == "AccessDenied" => {
                    return Err(refused("this key may not see the list of buckets. Put the bucket's name into the connection's folder"));
                }
                other => other?,
            };
            for b in each(&xml, "Bucket") {
                let name = first(b, "Name").unwrap_or_default();
                items.push(Item { name, is_dir: true, link: false, size: 0, modified: first(b, "CreationDate").and_then(|d| date(&d)) });
            }
            return Ok(items);
        }
        let prefix = if key.is_empty() { String::new() } else { format!("{key}/") };
        let mut token: Option<String> = None;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Fail::Cancelled);
            }
            let mut ask = Ask::new("GET", bucket, "").query("list-type", "2").query("delimiter", "/").query("encoding-type", "url").query("prefix", prefix.as_str());
            if let Some(t) = &token {
                ask = ask.query("continuation-token", t.as_str());
            }
            let xml = self.text(&ask, Some(cancel))?;
            for folder in each(&xml, "CommonPrefixes") {
                let full = url_decode(&first(folder, "Prefix").unwrap_or_default());
                let name = full.strip_prefix(&prefix).unwrap_or(&full).trim_end_matches('/');
                if !name.is_empty() {
                    items.push(Item { name: name.to_string(), is_dir: true, link: false, size: 0, modified: None });
                }
            }
            for file in each(&xml, "Contents") {
                let full = url_decode(&first(file, "Key").unwrap_or_default());
                let name = full.strip_prefix(&prefix).unwrap_or(&full);
                // The folder's own entry (a name that ends with "/") is no file.
                if name.is_empty() || name.contains('/') {
                    continue;
                }
                let size = first(file, "Size").and_then(|s| s.parse().ok()).unwrap_or(0);
                items.push(Item { name: name.to_string(), is_dir: false, link: false, size, modified: first(file, "LastModified").and_then(|d| date(&d)) });
            }
            token = first(&xml, "NextContinuationToken").filter(|_| first(&xml, "IsTruncated").as_deref() == Some("true"));
            if token.is_none() {
                break;
            }
        }
        items.retain(|i| self.server.hidden || !i.name.starts_with('.'));
        Ok(items)
    }

    /// Gives the file's bytes from `offset` on to `take`.
    pub fn fetch(&mut self, path: &str, offset: u64, cancel: &AtomicBool, take: &mut dyn FnMut(&[u8]) -> Done<()>) -> Done<()> {
        let (bucket, key) = split(path);
        let mut ask = Ask::new("GET", bucket, key);
        if offset > 0 {
            ask = ask.header("range", format!("bytes={offset}-"));
        }
        let answer = match self.ask(&ask, Some(cancel)) {
            // Asked to go on at the file's end: everything is here already.
            Err(Fail::Refused { .. }) if offset > 0 && self.code == "InvalidRange" => return Ok(()),
            other => other?,
        };
        if offset > 0 && answer.status().as_u16() != 206 {
            // 502, as a server without REST: the file is fetched from its beginning.
            return Err(Fail::Refused { code: 502, text: "the store sent the whole file instead of the rest".into() });
        }
        let mut body = answer.into_body().into_reader();
        let mut buf = vec![0; 1 << 16];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Fail::Cancelled);
            }
            match body.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => take(&buf[..n])?,
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Writes what `give` puts into the buffer (0: the end) as the file. One request for a
    /// small file; a big one goes in parts, and is only there once the last has arrived.
    pub fn send(&mut self, path: &str, offset: u64, cancel: &AtomicBool, give: &mut dyn FnMut(&mut [u8]) -> Done<usize>) -> Done<()> {
        let (bucket, key) = split(path);
        if key.is_empty() {
            return Err(refused("a file can't lie beside the buckets. Open a bucket first"));
        }
        if offset > 0 {
            return Err(Fail::Refused { code: 502, text: "a file in an S3 store can't be continued".into() });
        }
        let mut part = Vec::new();
        if !fill(&mut part, PART, give)? {
            return self.ask(&Ask::new("PUT", bucket, key).body(&part), Some(cancel)).map(|_| ());
        }
        let xml = self.text(&Ask::new("POST", bucket, key).query("uploads", ""), Some(cancel))?;
        let id = first(&xml, "UploadId").ok_or_else(|| Fail::Lost("the store didn't begin the upload".into()))?;
        let done = self.parts(bucket, key, &id, part, cancel, give);
        if done.is_err() {
            // Otherwise the parts stay in the store, unseen, and are paid for.
            let _ = self.ask(&Ask::new("DELETE", bucket, key).query("uploadId", id.as_str()), None);
        }
        done
    }

    /// The parts of a big upload, the first of which is read already, and its end.
    fn parts(&mut self, bucket: &str, key: &str, id: &str, mut part: Vec<u8>, cancel: &AtomicBool, give: &mut dyn FnMut(&mut [u8]) -> Done<usize>) -> Done<()> {
        let mut tags: Vec<String> = Vec::new();
        let mut more = true;
        loop {
            if !part.is_empty() {
                let number = (tags.len() + 1).to_string();
                let mut attempt = 1;
                let answer = loop {
                    let ask = Ask::new("PUT", bucket, key).query("partNumber", number.as_str()).query("uploadId", id).body(&part);
                    match self.ask(&ask, Some(cancel)) {
                        Err(Fail::Lost(_)) if attempt < PART_TRIES => {
                            attempt += 1;
                            std::thread::sleep(Duration::from_secs(1));
                        }
                        other => break other?,
                    }
                };
                let tag = answer.headers().get("etag").and_then(|t| t.to_str().ok()).unwrap_or_default().to_string();
                tags.push(tag);
            }
            if !more {
                break;
            }
            let size = (PART << (tags.len() / 1000).min(16)).min(MAX_PART);
            more = fill(&mut part, size, give)?;
        }
        let list: String = tags.iter().enumerate().map(|(i, tag)| format!("<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>", i + 1, escape(tag))).collect();
        let body = format!("<CompleteMultipartUpload>{list}</CompleteMultipartUpload>");
        let xml = self.text(&Ask::new("POST", bucket, key).query("uploadId", id).body(body.as_bytes()), Some(cancel))?;
        self.inner_error(&xml)
    }

    /// A folder: an empty entry whose name ends with "/", so that it shows while it is empty.
    /// Beside the buckets, a new bucket (the store says what its name may be).
    pub fn make_folder(&mut self, path: &str) -> Done<()> {
        let (bucket, key) = split(path);
        if key.is_empty() {
            // Amazon wants to hear the region again for every one but its first.
            let region = self.place(None).region;
            let place = if region == "us-east-1" { String::new() } else { format!("<CreateBucketConfiguration><LocationConstraint>{region}</LocationConstraint></CreateBucketConfiguration>") };
            return self.ask(&Ask::new("PUT", bucket, "").body(place.as_bytes()), None).map(|_| ());
        }
        let key = format!("{key}/");
        self.ask(&Ask::new("PUT", bucket, &key), None).map(|_| ())
    }

    pub fn delete_file(&mut self, path: &str) -> Done<()> {
        let (bucket, key) = split(path);
        if key.is_empty() {
            return Err(refused("that is a bucket, not a file"));
        }
        self.ask(&Ask::new("DELETE", bucket, key), None).map(|_| ())
    }

    /// Takes the folder's own entry away. A folder that still holds something stays, and so
    /// does a bucket: the store deletes only an empty one.
    pub fn delete_folder(&mut self, path: &str) -> Done<()> {
        let (bucket, key) = split(path);
        if key.is_empty() {
            return self.ask(&Ask::new("DELETE", bucket, ""), None).map(|_| ());
        }
        let prefix = format!("{key}/");
        self.ask(&Ask::new("DELETE", bucket, &prefix), None)?;
        if self.keys(bucket, &prefix, 1)?.is_empty() {
            Ok(())
        } else {
            Err(refused("the folder isn't empty"))
        }
    }

    /// S3 has no renaming: the file, or every file of the folder, is copied inside the store
    /// and the old one deleted after that.
    pub fn rename(&mut self, from: &str, to: &str) -> Done<()> {
        let ((from_bucket, from_key), (to_bucket, to_key)) = (split(from), split(to));
        if from_key.is_empty() || to_key.is_empty() {
            return Err(refused("a bucket can't be renamed"));
        }
        let to_folder = format!("{to_key}/");
        if self.head(to_bucket, to_key)?.is_some() || !self.keys(to_bucket, &to_folder, 1)?.is_empty() {
            return Err(refused("that name is taken already"));
        }
        if self.head(from_bucket, from_key)?.is_some() {
            self.copy(from_bucket, from_key, to_bucket, to_key)?;
            return self.ask(&Ask::new("DELETE", from_bucket, from_key), None).map(|_| ());
        }
        let from_folder = format!("{from_key}/");
        let keys = self.keys(from_bucket, &from_folder, usize::MAX)?;
        if keys.is_empty() {
            return Err(Fail::Refused { code: NO_SUCH_FILE, text: "there is nothing of that name".into() });
        }
        // First every copy, then every deletion: whatever goes wrong, nothing is lost.
        for key in &keys {
            self.copy(from_bucket, key, to_bucket, &format!("{to_folder}{}", &key[from_folder.len()..]))?;
        }
        for key in &keys {
            self.ask(&Ask::new("DELETE", from_bucket, key), None)?;
        }
        Ok(())
    }

    pub fn size(&mut self, path: &str) -> Done<u64> {
        let (bucket, key) = split(path);
        self.head(bucket, key)?.ok_or_else(|| Fail::Refused { code: NO_SUCH_FILE, text: "there is no such file".into() })
    }

    /// The store dates a file itself, when it arrives.
    pub fn set_modified(&mut self, _path: &str, _ms: i64) -> Done<()> {
        Err(refused("an S3 store keeps its own dates"))
    }

    pub fn quit(&mut self) {}

    // ---------- Requests ----------

    /// The size of the file, or None if there is none of that name.
    fn head(&mut self, bucket: &str, key: &str) -> Done<Option<u64>> {
        match self.ask(&Ask::new("HEAD", bucket, key), None) {
            Ok(answer) => Ok(Some(answer.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0))),
            Err(Fail::Refused { code: NO_SUCH_FILE, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Copies inside the store (up to 5 GB a file, S3's limit for one request).
    fn copy(&mut self, from_bucket: &str, from_key: &str, to_bucket: &str, to_key: &str) -> Done<()> {
        let source = format!("/{}/{}", enc(from_bucket, false), enc(from_key, true));
        let xml = self.text(&Ask::new("PUT", to_bucket, to_key).header("x-amz-copy-source", source), None)?;
        self.inner_error(&xml)
    }

    /// Up to `most` full names that begin with `prefix`, whatever follows it.
    fn keys(&mut self, bucket: &str, prefix: &str, most: usize) -> Done<Vec<String>> {
        let mut keys = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut ask = Ask::new("GET", bucket, "").query("list-type", "2").query("encoding-type", "url").query("prefix", prefix).query("max-keys", most.min(1000).to_string());
            if let Some(t) = &token {
                ask = ask.query("continuation-token", t.as_str());
            }
            let xml = self.text(&ask, None)?;
            keys.extend(each(&xml, "Contents").filter_map(|c| first(c, "Key")).map(|k| url_decode(&k)));
            token = first(&xml, "NextContinuationToken").filter(|_| first(&xml, "IsTruncated").as_deref() == Some("true"));
            if token.is_none() || keys.len() >= most {
                return Ok(keys);
            }
        }
    }

    /// Some answers say "200 OK" and hold an error all the same.
    fn inner_error(&mut self, xml: &str) -> Done<()> {
        if !xml.contains("<Error>") {
            return Ok(());
        }
        let (code, message) = (first(xml, "Code").unwrap_or_default(), first(xml, "Message").unwrap_or_default());
        self.note(&format!("< {code}: {message}"));
        Err(self.refusal(200, code, message))
    }

    /// The answer's text (the XML of a list, for example).
    fn text(&mut self, ask: &Ask<'_>, cancel: Option<&AtomicBool>) -> Done<String> {
        let answer = self.ask(ask, cancel)?;
        answer.into_body().with_config().limit(MAX_ANSWER).read_to_string().map_err(|e| self.gone(e, cancel))
    }

    /// Sends the request; an answer that isn't a yes comes back as the `Fail` it stands for.
    /// A store that says the bucket is in another region is asked again there, and remembered.
    fn ask(&mut self, ask: &Ask<'_>, cancel: Option<&AtomicBool>) -> Done<Answer> {
        let mut moved = false;
        loop {
            let place = self.places.get(ask.bucket).cloned().unwrap_or_else(|| self.place(None));
            let mut answer = self.once(ask, &place, cancel)?;
            let status = answer.status().as_u16();
            if (200..300).contains(&status) {
                self.code.clear();
                return Ok(answer);
            }
            let hint = answer.headers().get("x-amz-bucket-region").and_then(|v| v.to_str().ok()).map(str::to_string);
            let xml = answer.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default();
            let (code, message) = (first(&xml, "Code").unwrap_or_default(), first(&xml, "Message").unwrap_or_default());
            self.note(&format!("< {status} {code}: {message}"));
            let elsewhere = hint.or_else(|| first(&xml, "Region")).filter(|r| !r.is_empty() && *r != place.region);
            match elsewhere {
                Some(region) if !moved => {
                    moved = true;
                    let there = self.place(Some(&region));
                    self.places.insert(ask.bucket.to_string(), there);
                }
                _ => return Err(self.refusal(status, code, message)),
            }
        }
    }

    /// What a "no" of the store means for the job.
    fn refusal(&mut self, status: u16, code: String, message: String) -> Fail {
        let text = match (message.is_empty(), status) {
            (false, _) => format!("{} ({code})", message.trim_end_matches('.')),
            (true, 404) => "it isn't there".into(),
            (true, 403) => "this key isn't allowed to do that".into(),
            (true, _) => format!("HTTP {status}"),
        };
        self.code = code;
        match (self.code.as_str(), status) {
            ("InvalidAccessKeyId" | "SignatureDoesNotMatch" | "InvalidToken" | "ExpiredToken", _) => Fail::Login(text),
            ("RequestTimeout" | "SlowDown" | "InternalError" | "ServiceUnavailable", _) | (_, 500 | 502 | 503 | 504) => Fail::Lost(text),
            (_, 404) => Fail::Refused { code: NO_SUCH_FILE, text },
            _ => Fail::Refused { code: REFUSED, text },
        }
    }

    /// The connection's own address, or Amazon's for another region.
    fn place(&self, region: Option<&str>) -> Place {
        let s = &self.server;
        let scheme = if s.tls { "https" } else { "http" };
        let usual = if s.tls { 443 } else { 80 };
        let host = if s.host.is_empty() { "s3.amazonaws.com".to_string() } else { s.host.to_ascii_lowercase() };
        let amazon = host == "s3.amazonaws.com" || (host.starts_with("s3.") || host.starts_with("s3-")) && host.ends_with(".amazonaws.com");
        let host = match region {
            Some(r) if amazon => format!("s3.{r}.amazonaws.com"),
            _ => host,
        };
        let host = if s.port == 0 || s.port == usual { host } else { format!("{host}:{}", s.port) };
        let region = region.map(str::to_string).unwrap_or_else(|| if s.region.is_empty() { region_of(&host) } else { s.region.clone() });
        Place { base: format!("{scheme}://{host}"), host, region }
    }

    /// One signed request.
    fn once(&mut self, ask: &Ask<'_>, place: &Place, cancel: Option<&AtomicBool>) -> Done<Answer> {
        let stamp = list::to_stamp(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64));
        let (day, time) = stamp.split_at(8);
        let now = format!("{day}T{time}Z");
        let path = match (ask.bucket, ask.key) {
            ("", _) => "/".to_string(),
            (bucket, "") => format!("/{}", enc(bucket, false)),
            (bucket, key) => format!("/{}/{}", enc(bucket, false), enc(key, true)),
        };
        let mut query: Vec<String> = ask.query.iter().map(|(k, v)| format!("{}={}", enc(k, false), enc(v, false))).collect();
        query.sort();
        let query = query.join("&");
        let hash = hex(sha256(ask.body).as_ref());
        let mut signed: Vec<(&str, &str)> = vec![("host", &place.host), ("x-amz-content-sha256", &hash), ("x-amz-date", &now)];
        signed.extend(ask.headers.iter().filter(|(n, _)| n.starts_with("x-amz-")).map(|(n, v)| (*n, v.as_str())));
        signed.sort();
        let names = signed.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(";");
        let lines: String = signed.iter().map(|(n, v)| format!("{n}:{}\n", v.trim())).collect();
        let request = format!("{}\n{path}\n{query}\n{lines}\n{names}\n{hash}", ask.method);
        let scope = format!("{day}/{}/s3/aws4_request", place.region);
        let to_sign = format!("AWS4-HMAC-SHA256\n{now}\n{scope}\n{}", hex(sha256(request.as_bytes()).as_ref()));
        let mut key = hmac(format!("AWS4{}", self.server.password).as_bytes(), day.as_bytes());
        for step in [place.region.as_str(), "s3", "aws4_request"] {
            key = hmac(&key, step.as_bytes());
        }
        let signature = hex(&hmac(&key, to_sign.as_bytes()));
        let authorization = format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={signature}", self.server.user);

        let url = format!("{}{path}{}{query}", place.base, if query.is_empty() { "" } else { "?" });
        self.note(&format!("> {} {path}{}{query}", ask.method, if query.is_empty() { "" } else { "?" }));
        let mut request = ureq::http::Request::builder().method(ask.method).uri(&url).header("authorization", authorization);
        for (name, value) in signed.iter().filter(|(n, _)| *n != "host") {
            request = request.header(*name, *value);
        }
        for (name, value) in ask.headers.iter().filter(|(n, _)| !n.starts_with("x-amz-")) {
            request = request.header(*name, value);
        }
        let sends = matches!(ask.method, "PUT" | "POST");
        if sends {
            request = request.header("content-length", ask.body.len().to_string());
        }
        let bad = |e: ureq::http::Error| Fail::Local(OpError::new(ErrorKind::Other, format!("The address {url} can't be used: {e}")));
        let answer = if sends && !ask.body.is_empty() {
            let mut body = Body { rest: ask.body, cancel };
            self.agent.run(request.body(ureq::SendBody::from_reader(&mut body)).map_err(bad)?)
        } else {
            self.agent.run(request.body(ureq::SendBody::none()).map_err(bad)?)
        };
        answer.map_err(|e| self.gone(e, cancel))
    }

    /// What it means that no answer came.
    fn gone(&mut self, e: ureq::Error, cancel: Option<&AtomicBool>) -> Fail {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Fail::Cancelled;
        }
        let text = e.to_string();
        self.note(&format!("! {text}"));
        let host = &self.server.host;
        // However the TLS library's refusal is wrapped: it is never worth another try.
        if let Some((_, why)) = text.split_once("invalid peer certificate: ") {
            return Fail::Local(OpError::new(ErrorKind::Other, format!("This computer doesn't trust the certificate of {host} ({why}): somebody could be pretending to be this store.")));
        }
        match e {
            ureq::Error::HostNotFound => Fail::Local(OpError::new(ErrorKind::NotFound, format!("There is no server named {host}"))),
            ureq::Error::Protocol(_) => Fail::Local(OpError::new(ErrorKind::Other, format!("What answers at {host} isn't an S3 store. Is the address the store's S3 address, and the port right?"))),
            ureq::Error::Io(e) => e.into(),
            ureq::Error::Timeout(_) => Fail::Lost("the server doesn't answer".into()),
            other => Fail::Lost(other.to_string()),
        }
    }

    fn note(&mut self, line: &str) {
        if let Some(log) = &mut self.log {
            let _ = writeln!(log, "{line}");
        }
    }
}

/// The bytes of a request, given out until Cancel.
struct Body<'a> {
    rest: &'a [u8],
    cancel: Option<&'a AtomicBool>,
}

impl Read for Body<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(std::io::Error::other("cancelled"));
        }
        let n = buf.len().min(self.rest.len()).min(1 << 16);
        buf[..n].copy_from_slice(&self.rest[..n]);
        self.rest = &self.rest[n..];
        Ok(n)
    }
}

/// Fills `part` anew with up to `size` bytes from `give`; false when that was the end.
fn fill(part: &mut Vec<u8>, size: usize, give: &mut dyn FnMut(&mut [u8]) -> Done<usize>) -> Done<bool> {
    const STEP: usize = 1 << 18;
    part.clear();
    while part.len() < size {
        let at = part.len();
        part.resize(at + STEP.min(size - at), 0);
        let n = give(&mut part[at..])?;
        part.truncate(at + n);
        if n == 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn refused(text: &str) -> Fail {
    Fail::Refused { code: REFUSED, text: text.into() }
}

/// `/bucket/a/b` is the bucket and `a/b` in it.
fn split(path: &str) -> (&str, &str) {
    let path = path.trim_matches('/');
    path.split_once('/').unwrap_or((path, ""))
}

/// The region in an address such as `s3.eu-central-1.amazonaws.com` or
/// `s3.us-west-004.backblazeb2.com`; "us-east-1" where the address names none, which is what
/// stores without regions expect.
fn region_of(host: &str) -> String {
    let host = host.split(':').next().unwrap_or(host);
    let labels: Vec<&str> = host.split('.').collect();
    match labels.as_slice() {
        ["s3", region, _, _, ..] => region.to_string(),
        [first, "amazonaws", "com"] if first.starts_with("s3-") => first[3..].to_string(),
        _ => "us-east-1".into(),
    }
}

/// `2026-12-28T10:15:00.000Z` in milliseconds since 1970.
fn date(text: &str) -> Option<i64> {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    list::stamp(&digits)
}

fn sha256(bytes: &[u8]) -> ring::digest::Digest {
    ring::digest::digest(&ring::digest::SHA256, bytes)
}

fn hmac(key: &[u8], text: &[u8]) -> Vec<u8> {
    ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key), text).as_ref().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Percent-encoding as the signature wants it: everything but letters, digits and `-._~`, and
/// in a path the "/" stays.
fn enc(text: &str, path: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') || (path && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The names in a list come encoded (`encoding-type=url`), with "+" for a space.
fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match (bytes[i], code) {
            (_, Some(b)) => {
                out.push(b);
                i += 2;
            }
            (b'+', _) => out.push(b' '),
            (b, _) => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What stands between every `<tag>` and its `</tag>`. (The answers of S3 are made by a
/// machine: no attributes on these, and none of them inside itself.)
fn each<'a>(xml: &'a str, tag: &str) -> impl Iterator<Item = &'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut rest = xml;
    std::iter::from_fn(move || {
        let from = rest.find(&open)? + open.len();
        let to = from + rest[from..].find(&close)?;
        let inner = &rest[from..to];
        rest = &rest[to + close.len()..];
        Some(inner)
    })
}

/// The text of the first `<tag>`.
fn first(xml: &str, tag: &str) -> Option<String> {
    each(xml, tag).next().map(unescape)
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';') else { break };
        let name = &rest[1..end];
        let c = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16)).or_else(|| name.strip_prefix('#').map(str::parse)).and_then(Result::ok).and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_addresses() {
        assert_eq!(split("/"), ("", ""));
        assert_eq!(split("/photos"), ("photos", ""));
        assert_eq!(split("/photos/2026/a b.jpg"), ("photos", "2026/a b.jpg"));
        assert_eq!(enc("2026/a b+é.jpg", true), "2026/a%20b%2B%C3%A9.jpg");
        assert_eq!(enc("a/b", false), "a%2Fb");
        assert_eq!(url_decode("2026/a+b%2B%C3%A9.jpg"), "2026/a b+é.jpg");
        assert_eq!(region_of("s3.eu-central-1.amazonaws.com"), "eu-central-1");
        assert_eq!(region_of("s3.amazonaws.com"), "us-east-1");
        assert_eq!(region_of("s3-eu-west-1.amazonaws.com"), "eu-west-1");
        assert_eq!(region_of("s3.us-west-004.backblazeb2.com"), "us-west-004");
        assert_eq!(region_of("127.0.0.1:9000"), "us-east-1");
        assert_eq!(date("2026-12-28T10:15:00.000Z"), list::stamp("20261228101500"));
    }

    #[test]
    fn the_answers_are_read() {
        let xml = "<ListBucketResult xmlns=\"x\"><Name>b</Name><Prefix>a/</Prefix><IsTruncated>true</IsTruncated><Contents><Key>a/R&amp;D.txt</Key><Size>12</Size></Contents>\
                   <Contents><Key>a/two</Key><Size>3</Size></Contents><CommonPrefixes><Prefix>a/sub/</Prefix></CommonPrefixes><NextContinuationToken>t&#x31;&#50;</NextContinuationToken></ListBucketResult>";
        let keys: Vec<String> = each(xml, "Contents").filter_map(|c| first(c, "Key")).collect();
        assert_eq!(keys, ["a/R&D.txt", "a/two"]);
        assert_eq!(each(xml, "CommonPrefixes").filter_map(|c| first(c, "Prefix")).collect::<Vec<_>>(), ["a/sub/"]);
        assert_eq!(first(xml, "NextContinuationToken").as_deref(), Some("t12"));
        assert_eq!(first(xml, "Nothing"), None);
        assert_eq!(unescape("a & b &unknown; &lt;"), "a & b &unknown; <");
    }

    /// The example of Amazon's own description of the signature ("GET Object", in "Signature
    /// Calculations for the Authorization Header"), step by step.
    #[test]
    fn the_signature_is_amazons() {
        let secret = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
        let empty = hex(sha256(b"").as_ref());
        assert_eq!(empty, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        let request = format!("GET\n/test.txt\n\nhost:examplebucket.s3.amazonaws.com\nrange:bytes=0-9\nx-amz-content-sha256:{empty}\nx-amz-date:20130524T000000Z\n\nhost;range;x-amz-content-sha256;x-amz-date\n{empty}");
        let to_sign = format!("AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n{}", hex(sha256(request.as_bytes()).as_ref()));
        let mut key = hmac(format!("AWS4{secret}").as_bytes(), b"20130524");
        for step in ["us-east-1", "s3", "aws4_request"] {
            key = hmac(&key, step.as_bytes());
        }
        assert_eq!(hex(&hmac(&key, to_sign.as_bytes())), "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41");
    }
}
