//! The one-byte character sets of the Lister: Windows (ANSI) and DOS (the OEM code page).

use super::CP1252;

/// Windows-1252, the ANSI set this viewer has always used.
pub fn ansi(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| if (0x80..0xA0).contains(&b) { CP1252[(b - 0x80) as usize] } else { b as char }).collect()
}

/// `text` in the Windows set; None when a character isn't in it.
pub fn to_ansi(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|c| match CP1252.iter().position(|&x| x == c) {
            Some(i) => Some(0x80 + i as u8),
            None => u8::try_from(c as u32).ok().filter(|b| !(0x80..0xA0).contains(b)),
        })
        .collect()
}

/// The 256 characters of the PC's DOS code page (850 in Western Europe, 437 in the US…).
fn dos_table() -> &'static [char; 256] {
    static TABLE: std::sync::OnceLock<[char; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|b| dos_char(b as u8)))
}

#[cfg(windows)]
fn dos_char(b: u8) -> char {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
    if b < 0x80 {
        return b as char;
    }
    let mut out = [0u16; 2];
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, 0, &b, 1, out.as_mut_ptr(), 2) };
    if n == 1 { char::from_u32(out[0] as u32).unwrap_or('·') } else { '·' }
}

/// Without Windows there is no DOS code page to ask for: the original PC's upper half (437).
#[cfg(not(windows))]
fn dos_char(b: u8) -> char {
    const CP437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
    if b < 0x80 { b as char } else { CP437.chars().nth(b as usize - 0x80).unwrap_or('·') }
}

pub fn dos(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| dos_table()[b as usize]).collect()
}

/// `text` in the DOS set; None when a character isn't in it.
pub fn to_dos(text: &str) -> Option<Vec<u8>> {
    text.chars().map(|c| dos_table().iter().position(|&x| x == c).map(|i| i as u8)).collect()
}

/// The 256 characters of a set, for the binary and hex columns.
pub fn table(dos_set: bool) -> String {
    let all: Vec<u8> = (0..=255).collect();
    if dos_set { dos(&all) } else { ansi(&all) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sets_go_there_and_back() {
        assert_eq!(ansi(&[0x80, 0xE9]), "€é");
        assert_eq!(to_ansi("€é"), Some(vec![0x80, 0xE9]));
        assert_eq!(to_ansi("漢"), None);
        assert_eq!(dos(&[0x82]), "é", "the same place in 437 and 850");
        assert_eq!(to_dos("é"), Some(vec![0x82]));
        assert_eq!(to_dos("漢"), None);
        assert_eq!(table(true).chars().count(), 256);
        assert_eq!(table(false).chars().nth(0x41), Some('A'));
    }
}
