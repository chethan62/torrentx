//! Presentation of a result: the colours a seed count or a category gets.
//!
//! These lived in `jackett.rs`, which meant the search/network layer imported
//! `egui::Color32` — a headless build would have needed the GUI toolkit to
//! decide what colour a row is. The bands themselves are the row badge's (and
//! `hlth_lbl`'s) business; this module only paints them.

use eframe::egui::Color32;

use crate::themes::{Pal, readable, rgb};

pub(crate) fn seed_col(s: u32) -> Color32 {
    if s > 500 {
        rgb(34, 197, 94)
    } else if s > 100 {
        rgb(74, 222, 128)
    } else if s > 10 {
        rgb(245, 158, 11)
    } else if s > 0 {
        rgb(249, 115, 22)
    } else {
        rgb(239, 68, 68)
    }
}

pub(crate) fn cat_col(cat: &str) -> Color32 {
    match cat.split('/').next().unwrap_or("").trim() {
        "Movies" => rgb(245, 158, 11),
        "TV" => rgb(59, 130, 246),
        "Music" => rgb(16, 185, 129),
        "Games" => rgb(139, 92, 246),
        "Software" => rgb(6, 182, 212),
        "Anime" => rgb(236, 72, 153),
        "Books" => rgb(249, 115, 22),
        _ => rgb(100, 116, 139),
    }
}

/// Seed-band colour lifted to AA contrast on the active theme's surfaces.
pub(crate) fn seed_col_on(s: u32, pal: &Pal) -> Color32 {
    readable(pal, seed_col(s))
}

/// Category colour lifted to AA contrast on the active theme's surfaces.
pub(crate) fn cat_col_on(cat: &str, pal: &Pal) -> Color32 {
    readable(pal, cat_col(cat))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jackett::hlth_lbl;

    #[test]
    fn status_and_category_colours_clear_aa_on_light_surfaces() {
        for t in crate::themes::Theme::all() {
            let pal = crate::themes::Pal::from(t, None);
            for c in [
                seed_col_on(0, &pal),
                seed_col_on(5, &pal),
                seed_col_on(20, &pal),
                seed_col_on(200, &pal),
                seed_col_on(900, &pal),
                cat_col_on("Movies", &pal),
                cat_col_on("TV", &pal),
                cat_col_on("Books", &pal),
                cat_col_on("Unknown", &pal),
            ] {
                for bg in [pal.bg, pal.surface, pal.surface2] {
                    assert!(
                        crate::themes::contrast(bg, c) >= 4.5,
                        "{t:?}: {c:?} on {bg:?} is {:.2}:1",
                        crate::themes::contrast(bg, c)
                    );
                }
            }
        }
    }

    /// The colour must follow the same bands as `hlth_lbl`, or a row's badge and
    /// its dot disagree about the same seed count: DEAD is 0 alone, DYING 1–10,
    /// SLOW 11–100, GOOD 101–500, HOT above that.
    #[test]
    fn seed_colour_follows_the_health_bands() {
        let c = |s: u32| seed_col(s);
        assert_ne!(c(0), c(1), "0 is DEAD, 1 is DYING");
        assert_eq!(c(1), c(10), "1 and 10 are both DYING");
        assert_ne!(c(10), c(11), "10 vs 11 crosses into SLOW");
        assert_eq!(c(11), c(100), "11 and 100 are both SLOW");
        assert_ne!(c(100), c(101), "100 vs 101 crosses into GOOD");
        assert_eq!(c(101), c(500), "101 and 500 are both GOOD");
        assert_ne!(c(500), c(501), "500 vs 501 crosses into HOT");
    }

    #[test]
    fn health_labels_follow_the_bands() {
        assert_eq!(hlth_lbl(0), "DEAD");
        assert_eq!(hlth_lbl(1), "DYING");
        assert_eq!(hlth_lbl(11), "SLOW");
        assert_eq!(hlth_lbl(101), "GOOD");
        assert_eq!(hlth_lbl(501), "HOT");
    }

    #[test]
    fn a_category_colour_keys_on_the_first_segment() {
        assert_eq!(cat_col("TV/HD"), cat_col("TV"));
        assert_ne!(cat_col("TV"), cat_col("Movies"));
        assert_eq!(cat_col(""), cat_col("Unknown"), "unknown shares one colour");
    }
}
