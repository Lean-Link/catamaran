//! BinHex 4.0 (RFC 1741), read only: a Macintosh file as text between two colons. The text is
//! six bits a character, then run-length packed; inside are a header (name, sizes), the data
//! fork and the resource fork, each with a checksum.

const ALPHABET: &[u8; 64] = b"!\"#$%&'()*+,-012345689@ABCDEFGHIJKLMNPQRSTUVXYZ[`abcdefhijklmpqr";
/// Mac OS Roman, 0x80..=0xFF (0xF0 is Apple's logo, which has no character of its own).
const MAC_ROMAN: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø\
    ¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ_ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

/// The line every BinHex file has before its first colon.
pub fn is_banner(line: &[u8]) -> bool {
    const TEXT: &[u8] = b"(This file must be converted with BinHex";
    line.len() >= TEXT.len() && line[..TEXT.len()].eq_ignore_ascii_case(TEXT)
}

#[derive(Debug, PartialEq)]
pub enum Event {
    /// The header: the file's name and the sizes of its two forks.
    File { name: String, data: u64, resource: u64 },
    /// Bytes of the fork being read (the data fork first).
    Bytes(Vec<u8>),
    /// A fork is complete; whether its checksum was right.
    ForkEnd(bool),
    /// The header doesn't make sense: nothing more comes.
    Broken,
}

#[derive(PartialEq)]
enum Stage {
    Header,
    Fork,
    Checksum,
    Done,
}

pub struct BinHex {
    acc: u32,
    bits: u8,
    started: bool,
    /// The byte a run repeats, and whether the last byte was the run marker.
    last: u8,
    marker: bool,
    stage: Stage,
    /// The header or a checksum while it is being read.
    held: Vec<u8>,
    left: u64,
    resource: Option<u64>,
    crc: u16,
}

pub fn crc(mut crc: u16, bytes: &[u8]) -> u16 {
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

impl Default for BinHex {
    fn default() -> Self {
        BinHex { acc: 0, bits: 0, started: false, last: 0, marker: false, stage: Stage::Header, held: Vec::new(), left: 0, resource: None, crc: 0 }
    }
}

impl BinHex {
    pub fn done(&self) -> bool {
        self.stage == Stage::Done
    }

    pub fn feed(&mut self, line: &[u8], out: &mut Vec<Event>) {
        for &c in line {
            if self.done() {
                return;
            }
            if c == b':' {
                if self.started {
                    return; // the closing colon: what is still missing shows as "ends early"
                }
                self.started = true;
                continue;
            }
            if !self.started {
                continue;
            }
            let Some(v) = ALPHABET.iter().position(|&a| a == c) else { continue };
            self.acc = (self.acc << 6) | v as u32;
            self.bits += 6;
            if self.bits >= 8 {
                self.bits -= 8;
                self.unpack((self.acc >> self.bits) as u8, out);
            }
        }
    }

    /// Runs: a byte, 0x90, how often it stands there in all (0: a real 0x90).
    fn unpack(&mut self, b: u8, out: &mut Vec<Event>) {
        if std::mem::take(&mut self.marker) {
            if b == 0 {
                self.last = 0x90;
                self.push(0x90, out);
            } else {
                for _ in 1..b {
                    self.push(self.last, out);
                }
            }
        } else if b == 0x90 {
            self.marker = true;
        } else {
            self.last = b;
            self.push(b, out);
        }
    }

    fn push(&mut self, b: u8, out: &mut Vec<Event>) {
        match self.stage {
            Stage::Header => {
                self.held.push(b);
                // Length, name, a zero, type and creator (8), flags (2), two sizes (8), checksum (2).
                let name = self.held[0] as usize;
                if self.held.len() < name + 22 {
                    return;
                }
                let head = std::mem::take(&mut self.held);
                let at = |i: usize| u32::from_be_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]) as u64;
                let sum = u16::from_be_bytes([head[name + 20], head[name + 21]]);
                if name == 0 || crc(0, &head[..name + 20]) != sum {
                    self.stage = Stage::Done;
                    return out.push(Event::Broken);
                }
                let (data, resource) = (at(name + 12), at(name + 16));
                out.push(Event::File { name: mac_text(&head[1..=name]), data, resource });
                self.resource = Some(resource);
                self.begin(data);
            }
            Stage::Fork => {
                match out.last_mut() {
                    Some(Event::Bytes(v)) => v.push(b),
                    _ => out.push(Event::Bytes(vec![b])),
                }
                self.crc = crc(self.crc, &[b]);
                self.left -= 1;
                if self.left == 0 {
                    self.stage = Stage::Checksum;
                }
            }
            Stage::Checksum => {
                self.held.push(b);
                if self.held.len() == 2 {
                    out.push(Event::ForkEnd(u16::from_be_bytes([self.held[0], self.held[1]]) == self.crc));
                    self.held.clear();
                    match self.resource.take() {
                        Some(size) => self.begin(size),
                        None => self.stage = Stage::Done,
                    }
                }
            }
            Stage::Done => {}
        }
    }

    fn begin(&mut self, size: u64) {
        self.left = size;
        self.crc = 0;
        self.stage = if size == 0 { Stage::Checksum } else { Stage::Fork };
    }
}

fn mac_text(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| if b < 0x80 { b as char } else { MAC_ROMAN.chars().nth(b as usize - 0x80).unwrap_or('_') }).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A BinHex file, for the tests: Catamaran itself only reads them.
    pub fn encode(name: &[u8], data: &[u8], resource: &[u8]) -> String {
        let mut raw = vec![name.len() as u8];
        raw.extend_from_slice(name);
        raw.extend_from_slice(b"\0TEXTttxt\0\0");
        raw.extend_from_slice(&(data.len() as u32).to_be_bytes());
        raw.extend_from_slice(&(resource.len() as u32).to_be_bytes());
        raw.extend_from_slice(&crc(0, &raw).to_be_bytes());
        for fork in [data, resource] {
            raw.extend_from_slice(fork);
            raw.extend_from_slice(&crc(0, fork).to_be_bytes());
        }
        let mut packed = Vec::new();
        let mut i = 0;
        while i < raw.len() {
            let run = raw[i..].iter().take(255).take_while(|&&b| b == raw[i]).count();
            packed.push(raw[i]);
            if raw[i] == 0x90 {
                packed.push(0);
            }
            if run > 3 {
                packed.extend_from_slice(&[0x90, run as u8]);
                i += run;
            } else {
                i += 1;
            }
        }
        let mut text = String::from(":");
        for chunk in packed.chunks(3) {
            let mut quad = Vec::new();
            super::super::quad(chunk, |v| ALPHABET[v as usize], &mut quad);
            quad.truncate(chunk.len() + 1);
            text.push_str(std::str::from_utf8(&quad).unwrap());
        }
        text.push(':');
        let lines: Vec<&str> = text.as_bytes().chunks(64).map(|l| std::str::from_utf8(l).unwrap()).collect();
        format!("(This file must be converted with BinHex 4.0)\r\n\r\n{}\r\n", lines.join("\r\n"))
    }

    #[test]
    fn the_checksum_and_the_character_set_are_the_published_ones() {
        assert_eq!(crc(0, b"123456789"), 0x31C3);
        assert_eq!(MAC_ROMAN.chars().count(), 128);
        assert_eq!(mac_text(b"caf\x8e \xdb"), "café €");
    }

    #[test]
    fn both_forks_come_back_with_their_runs() {
        let data = [b"aaaaaaaaaa\x90\x90\x90\x90\x90 b".as_slice(), &[7u8; 700]].concat();
        let mut events = Vec::new();
        let mut hex = BinHex::default();
        for line in encode(b"My File", &data, b"res").lines().skip(1) {
            hex.feed(line.as_bytes(), &mut events);
        }
        assert!(hex.done());
        assert_eq!(events[0], Event::File { name: "My File".into(), data: data.len() as u64, resource: 3 });
        let forks: Vec<Vec<u8>> = events
            .split(|e| matches!(e, Event::ForkEnd(true)))
            .map(|part| part.iter().flat_map(|e| if let Event::Bytes(b) = e { b.clone() } else { vec![] }).collect())
            .collect();
        assert_eq!(forks, [data, b"res".to_vec(), vec![]]);
    }
}
