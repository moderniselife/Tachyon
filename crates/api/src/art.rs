//! Stand-in artwork colours: picked from the title until real artwork is fetched.
//! Every pair passes 4.5:1 contrast for the ink on the background.

use sha2::{Digest, Sha256};

/// (background, ink) pairs in the Tachyon look.
pub const PALETTE: &[(&str, &str)] = &[
    ("#E8DCC4", "#1B1B1B"),
    ("#B3263A", "#FFF4E6"),
    ("#7FB7E6", "#0D2A4A"),
    ("#2A1A14", "#F0B35A"),
    ("#1E3A3A", "#E7F6F2"),
    ("#F2E14C", "#14140F"),
    ("#2B2B2E", "#F28B8F"),
    ("#F3C9B9", "#6B1F2A"),
    ("#0F1B2E", "#9CC5FF"),
    ("#F08A24", "#1A1206"),
    ("#2F6FD6", "#FFFFFF"),
    ("#D7E3EC", "#18324A"),
    ("#E9F0E1", "#23402B"),
    ("#B9E3F5", "#14304A"),
    ("#1F2A44", "#F0B35A"),
    ("#F7D6DE", "#5B1F33"),
    ("#C8302A", "#FFFFFF"),
    ("#3B2A5C", "#E9DDFF"),
];

pub fn colours(name: &str) -> (&'static str, &'static str) {
    let digest = Sha256::digest(name.trim().to_lowercase().as_bytes());
    PALETTE[digest[0] as usize % PALETTE.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(hex: &str) -> f64 {
        let c = |i: usize| {
            let v = u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f64 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * c(1) + 0.7152 * c(3) + 0.0722 * c(5)
    }

    #[test]
    fn palette_contrast_passes() {
        for (bg, ink) in PALETTE {
            let (a, b) = (luminance(bg), luminance(ink));
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 4.5, "{bg} / {ink} = {ratio:.2}");
        }
    }

    #[test]
    fn stable_and_case_insensitive() {
        assert_eq!(colours("One Piece"), colours(" one piece "));
    }
}
