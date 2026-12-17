//! Release-name classification for the result filter chips.
//!
//! Pure string matching over lowercased, separator-split tokens — no regex
//! crate and no heuristics beyond the tags the chips use (resolution, HDR,
//! codec). Whole-token matches only, so `A264` never reads as x264.

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Res {
    Sd,
    Hd,
    Fhd,
    Uhd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    X264,
    X265,
    Av1,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Tags {
    pub(crate) res: Option<Res>,
    pub(crate) hdr: bool,
    pub(crate) codec: Option<Codec>,
}

const RES_UHD: &[&str] = &["2160p", "4k"];
const RES_FHD: &[&str] = &["1080p"];
const RES_HD: &[&str] = &["720p"];
const RES_SD: &[&str] = &["480p", "576p"];
const HDR: &[&str] = &[
    "hdr",
    "hdr10",
    "hdr10plus",
    "dv",
    "dovi",
    "10bit",
    "dolbyvision",
];
const X265: &[&str] = &["x265", "hevc", "h265"];
const X264: &[&str] = &["x264", "h264", "avc"];
const AV1: &[&str] = &["av1"];

/// Classify one release title. Missing tags stay `None`/false — a title with no
/// resolution tag is kept by every chip except that no resolution chip selects it.
pub(crate) fn classify(title: &str) -> Tags {
    let lower = title.to_lowercase();
    // Dotted codec names are one token in practice ("h.265", "Dolby.Vision").
    let norm = lower
        .replace("h.265", "h265")
        .replace("h.264", "h264")
        .replace("dolby.vision", "dolbyvision");
    let tokens: Vec<&str> = norm
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let has = |set: &[&str]| tokens.iter().any(|t| set.contains(t));
    let res = if has(RES_UHD) {
        Some(Res::Uhd)
    } else if has(RES_FHD) {
        Some(Res::Fhd)
    } else if has(RES_HD) {
        Some(Res::Hd)
    } else if has(RES_SD) {
        Some(Res::Sd)
    } else {
        None
    };
    let codec = if has(X265) {
        Some(Codec::X265)
    } else if has(X264) {
        Some(Codec::X264)
    } else if has(AV1) {
        Some(Codec::Av1)
    } else {
        None
    };
    Tags {
        res,
        hdr: has(HDR),
        codec,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_release_names() {
        let t = classify("Dune Part Two 2024 2160p WEB-DL DV HDR10 x265-GRP");
        assert_eq!(t.res, Some(Res::Uhd));
        assert!(t.hdr);
        assert_eq!(t.codec, Some(Codec::X265));

        let t = classify("Show S01E01 720p HDTV x264-LOL");
        assert_eq!(t.res, Some(Res::Hd));
        assert!(!t.hdr);
        assert_eq!(t.codec, Some(Codec::X264));

        let t = classify("Movie.2019.1080p.BluRay.H.264");
        assert_eq!(t.res, Some(Res::Fhd));
        assert_eq!(t.codec, Some(Codec::X264));

        let t = classify("Film 480p av1");
        assert_eq!(t.res, Some(Res::Sd));
        assert_eq!(t.codec, Some(Codec::Av1));

        let t = classify("Something Dolby.Vision 1080p hevc");
        assert!(t.hdr);
        assert_eq!(t.codec, Some(Codec::X265));
    }

    #[test]
    fn matches_whole_tokens_only() {
        let t = classify("A264 rip");
        assert_eq!(t.codec, None);
        assert_eq!(classify("").res, None);
        assert_eq!(classify("plain title"), Tags::default());
    }
}
