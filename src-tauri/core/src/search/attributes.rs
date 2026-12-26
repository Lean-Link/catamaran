//! Search by attributes: each one must be set, must not be set, or doesn't matter (None).

use serde::Deserialize;
use std::fs::Metadata;

#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Attributes {
    pub readonly: Option<bool>,
    pub archive: Option<bool>,
    pub hidden: Option<bool>,
    pub system: Option<bool>,
    pub compressed: Option<bool>,
    pub encrypted: Option<bool>,
}

impl Attributes {
    pub fn wanted(&self) -> bool {
        *self != Self::default()
    }

    #[cfg(windows)]
    pub fn fit(&self, meta: &Metadata) -> bool {
        use std::os::windows::fs::MetadataExt;
        self.fit_bits(meta.file_attributes())
    }

    /// Elsewhere only read-only exists.
    #[cfg(not(windows))]
    pub fn fit(&self, meta: &Metadata) -> bool {
        self.fit_bits(u32::from(meta.permissions().readonly()))
    }

    fn fit_bits(&self, bits: u32) -> bool {
        [(self.readonly, 0x1), (self.hidden, 0x2), (self.system, 0x4), (self.archive, 0x20), (self.compressed, 0x800), (self.encrypted, 0x4000)]
            .iter()
            .all(|&(want, bit)| want.is_none_or(|w| w == (bits & bit != 0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_attribute_counts_only_when_chosen() {
        let a = Attributes { readonly: Some(true), hidden: Some(false), ..Attributes::default() };
        assert!(a.wanted() && !Attributes::default().wanted());
        assert!(a.fit_bits(0x1) && a.fit_bits(0x21));
        assert!(!a.fit_bits(0x3) && !a.fit_bits(0x20));
        assert!(Attributes::default().fit_bits(0xffff));
    }
}
