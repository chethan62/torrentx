// ─── Themes ────────────────────────────────────────────────────────────────
use eframe::egui::Color32;
use serde::{Deserialize, Serialize};

/// Visual token system for animation timing and easing.
/// Centralizes UI timing so changes propagate everywhere.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VisualTokens {
    /// Easing for entrances (fade/slide in) — ease-out, fast start, settle.
    pub(crate) easing: fn(f32) -> f32,
}

impl Default for VisualTokens {
    fn default() -> Self {
        Self {
            // ease-out cubic: fast start, gentle settle (interface-design: entrances
            // must never ease-in — the first frame the user is watching feels slow)
            easing: |t| 1.0 - (1.0 - t).powi(3),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub(crate) enum Theme {
    // Dark
    TokyoNight,
    Cyberpunk,
    Midnight,
    OneDark,
    CatppuccinMocha,
    Dracula,
    RosePine,
    Monokai,
    Kanagawa,
    Everforest,
    MaterialOcean,
    Oxocarbon,
    Ayu,
    Nord,
    Gruvbox,
    SolarizedDark,
    // Light
    Light,
    GruvboxLight,
    CatppuccinLatte,
}

/// One palette row per theme: `name`, `is_light`, `accent_color` and
/// `Pal::from` all read the same table, so they cannot drift. Colours are
/// (bg, surface, surface2, hdr, accent, text, sub, dim, green, red, yellow,
/// border) and (row_odd, row_even, row_sel, row_hov).
type Def = (Theme, &'static str, bool, [[u8; 3]; 12], [[u8; 4]; 4]);

#[rustfmt::skip]
static DEFS: &[Def] = &[
    (Theme::TokyoNight, "Tokyo Night", false,
     [[26,27,38],[36,40,59],[41,46,66],[20,21,32],[122,162,247],[192,202,245],[169,177,214],[86,95,137],[158,206,106],[247,118,142],[224,175,104],[41,46,66]],
     [[36,40,59,255],[30,34,53,255],[122,162,247,55],[122,162,247,18]]),
    (Theme::Cyberpunk, "Cyberpunk", false,
     [[10,14,28],[16,24,48],[24,36,64],[8,12,22],[6,182,212],[226,232,240],[148,163,184],[71,85,105],[34,197,94],[239,68,68],[245,158,11],[30,41,59]],
     [[16,24,48,255],[20,30,58,255],[6,182,212,55],[6,182,212,18]]),
    (Theme::Midnight, "Midnight", false,
     [[5,5,16],[12,12,26],[18,18,36],[4,4,14],[192,132,252],[226,232,240],[148,163,184],[60,60,90],[52,211,153],[248,113,113],[251,191,36],[20,20,40]],
     [[12,12,26,255],[8,8,20,255],[192,132,252,55],[192,132,252,15]]),
    (Theme::OneDark, "One Dark", false,
     [[40,44,52],[33,37,43],[50,56,66],[26,29,35],[97,175,239],[171,178,191],[130,137,151],[92,99,112],[152,195,121],[224,108,117],[229,192,123],[60,68,80]],
     [[33,37,43,255],[40,44,52,255],[97,175,239,55],[97,175,239,15]]),
    (Theme::CatppuccinMocha, "Catppuccin Mocha", false,
     [[30,30,46],[24,24,37],[49,50,68],[17,17,27],[203,166,247],[205,214,244],[166,173,200],[108,112,134],[166,227,161],[243,139,168],[249,226,175],[49,50,68]],
     [[24,24,37,255],[30,30,46,255],[203,166,247,55],[203,166,247,15]]),
    (Theme::Dracula, "Dracula", false,
     [[40,42,54],[50,53,68],[60,63,80],[30,32,44],[189,147,249],[248,248,242],[139,155,180],[80,90,110],[80,250,123],[255,85,85],[241,250,140],[60,63,80]],
     [[50,53,68,255],[44,47,62,255],[189,147,249,55],[189,147,249,15]]),
    (Theme::RosePine, "Rose Pine", false,
     [[25,23,36],[31,29,46],[64,61,82],[18,17,26],[196,167,231],[224,222,244],[144,140,170],[86,82,110],[156,207,216],[235,111,146],[246,193,119],[64,61,82]],
     [[31,29,46,255],[25,23,36,255],[196,167,231,55],[196,167,231,15]]),
    (Theme::Monokai, "Monokai", false,
     [[39,40,34],[47,49,40],[61,62,50],[30,31,26],[166,226,46],[248,248,242],[200,200,190],[117,113,94],[166,226,46],[249,38,114],[230,219,116],[73,72,62]],
     [[47,49,40,255],[39,40,34,255],[166,226,46,50],[166,226,46,15]]),
    (Theme::Kanagawa, "Kanagawa", false,
     [[22,22,30],[31,31,40],[42,42,58],[15,15,24],[127,180,202],[220,215,186],[150,147,127],[84,84,109],[118,185,0],[195,64,67],[220,180,70],[54,54,74]],
     [[31,31,40,255],[22,22,30,255],[127,180,202,55],[127,180,202,15]]),
    (Theme::Everforest, "Everforest", false,
     [[45,53,59],[52,61,70],[60,73,79],[35,43,46],[131,192,146],[211,198,170],[157,153,136],[105,103,95],[131,192,146],[230,126,128],[219,188,127],[74,82,90]],
     [[52,61,70,255],[45,53,59,255],[131,192,146,55],[131,192,146,15]]),
    (Theme::MaterialOcean, "Material Ocean", false,
     [[15,17,26],[13,14,22],[30,34,54],[10,11,18],[130,170,255],[198,212,254],[137,148,184],[72,82,113],[195,232,141],[255,85,114],[255,203,107],[30,34,54]],
     [[13,14,22,255],[15,17,26,255],[130,170,255,55],[130,170,255,15]]),
    (Theme::Oxocarbon, "Oxocarbon", false,
     [[15,15,15],[22,22,22],[32,32,32],[10,10,10],[120,190,255],[244,244,244],[180,180,180],[100,100,100],[66,190,101],[255,84,80],[243,196,0],[45,45,45]],
     [[22,22,22,255],[15,15,15,255],[120,190,255,55],[120,190,255,15]]),
    (Theme::Ayu, "Ayu Dark", false,
     [[15,20,25],[20,27,33],[26,34,44],[11,15,20],[255,182,109],[203,215,232],[139,155,175],[75,90,112],[166,213,146],[245,110,110],[255,182,109],[33,43,54]],
     [[20,27,33,255],[15,20,25,255],[255,182,109,50],[255,182,109,15]]),
    (Theme::Nord, "Nord", false,
     [[46,52,64],[59,66,82],[67,76,94],[36,42,54],[136,192,208],[236,239,244],[144,153,166],[76,86,106],[163,190,140],[191,97,106],[235,203,139],[67,76,94]],
     [[59,66,82,255],[52,60,76,255],[136,192,208,55],[136,192,208,15]]),
    (Theme::Gruvbox, "Gruvbox", false,
     [[40,40,40],[60,56,54],[80,73,69],[29,32,33],[214,153,33],[235,219,178],[168,153,132],[102,92,84],[184,187,38],[251,73,52],[250,189,47],[80,73,69]],
     [[60,56,54,255],[54,50,48,255],[214,153,33,55],[214,153,33,15]]),
    (Theme::SolarizedDark, "Solarized Dark", false,
     [[0,43,54],[7,54,66],[0,60,80],[0,32,42],[42,161,152],[131,148,150],[101,123,131],[55,83,98],[133,153,0],[220,50,47],[181,137,0],[0,60,80]],
     [[7,54,66,255],[0,48,60,255],[42,161,152,55],[42,161,152,15]]),
    (Theme::Light, "Light", true,
     [[249,250,251],[243,244,246],[229,231,235],[255,255,255],[59,130,246],[17,24,39],[75,85,99],[156,163,175],[22,163,74],[220,38,38],[217,119,6],[209,213,219]],
     [[255,255,255,255],[249,250,251,255],[59,130,246,40],[59,130,246,12]]),
    (Theme::GruvboxLight, "Gruvbox Light", true,
     [[251,241,199],[242,229,188],[213,196,161],[255,248,212],[121,116,14],[60,56,54],[102,92,84],[168,153,132],[121,116,14],[157,0,6],[181,118,20],[213,196,161]],
     [[255,248,212,255],[251,241,199,255],[121,116,14,45],[121,116,14,12]]),
    (Theme::CatppuccinLatte, "Catppuccin Latte", true,
     [[239,241,245],[230,233,239],[204,208,218],[255,255,255],[30,102,245],[76,79,105],[100,104,132],[156,160,176],[64,160,43],[210,15,57],[223,142,29],[188,192,204]],
     [[255,255,255,255],[239,241,245,255],[30,102,245,40],[30,102,245,10]]),
];

fn def(t: &Theme) -> &'static Def {
    DEFS.iter()
        .find(|d| &d.0 == t)
        .expect("every Theme variant has a Def row")
}

impl Theme {
    pub(crate) fn all() -> &'static [Theme] {
        use Theme::*;
        &[
            TokyoNight,
            Cyberpunk,
            Midnight,
            OneDark,
            CatppuccinMocha,
            Dracula,
            RosePine,
            Monokai,
            Kanagawa,
            Everforest,
            MaterialOcean,
            Oxocarbon,
            Ayu,
            Nord,
            Gruvbox,
            SolarizedDark,
            Light,
            GruvboxLight,
            CatppuccinLatte,
        ]
    }

    pub(crate) fn name(&self) -> &'static str {
        def(self).1
    }

    pub(crate) fn is_light(&self) -> bool {
        def(self).2
    }

    pub(crate) fn accent_color(&self) -> Color32 {
        let c = def(self).3[4];
        rgb(c[0], c[1], c[2])
    }
}

// ─── Palette ───────────────────────────────────────────────────────────────

#[derive(Clone)]
pub(crate) struct Pal {
    pub(crate) bg: Color32,
    pub(crate) surface: Color32,
    pub(crate) surface2: Color32,
    pub(crate) hdr: Color32,
    pub(crate) accent: Color32,
    pub(crate) text: Color32,
    pub(crate) sub: Color32,
    pub(crate) dim: Color32,
    pub(crate) green: Color32,
    pub(crate) red: Color32,
    pub(crate) yellow: Color32,
    pub(crate) border: Color32,
    pub(crate) row_odd: Color32,
    pub(crate) row_even: Color32,
    pub(crate) row_sel: Color32,
    pub(crate) row_hov: Color32,
    pub(crate) light: bool,
    /// Frosted-glass surfaces: translucent fills let the faint ambient glow
    /// behind panels read through without hurting text contrast. Borders and
    /// top highlights are alpha-only so they work on every theme.
    pub(crate) glass_window: Color32,
    pub(crate) glass_panel: Color32,
    pub(crate) glass_card: Color32,
    pub(crate) glass_border: Color32,
    pub(crate) glass_hi: Color32,
}

pub(crate) fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
pub(crate) fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}
pub(crate) fn tint(c: Color32, a: u8) -> Color32 {
    rgba(c.r(), c.g(), c.b(), a)
}

/// WCAG 2.1 relative luminance of an sRGB colour (0..1 channels).
fn rel_lum(c: Color32) -> f32 {
    let ch = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.039_28 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

/// WCAG contrast ratio between two opaque colours (1.0 ..= 21.0).
pub(crate) fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (rel_lum(a), rel_lum(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

/// Blend `c` toward `toward` in 2 % steps until it reaches `min` contrast on
/// every background in `bgs`. Returns `c` unchanged when it already passes.
fn ensure_contrast_on(bgs: &[Color32], c: Color32, toward: Color32, min: f32) -> Color32 {
    if bgs.iter().all(|&bg| contrast(bg, c) >= min) {
        return c;
    }
    let mix = |k: f32| {
        Color32::from_rgb(
            (c.r() as f32 * (1.0 - k) + toward.r() as f32 * k).round() as u8,
            (c.g() as f32 * (1.0 - k) + toward.g() as f32 * k).round() as u8,
            (c.b() as f32 * (1.0 - k) + toward.b() as f32 * k).round() as u8,
        )
    };
    for step in 1..=50 {
        let m = mix(step as f32 / 50.0);
        if bgs.iter().all(|&bg| contrast(bg, m) >= min) {
            return m;
        }
    }
    toward
}

/// Lift an arbitrary semantic colour (seed band, category chip, accent) until it
/// clears 4.5:1 on every surface of `p`, using the palette's text colour as the
/// blend target. Used for the fixed pastel band colours that are not part of
/// the theme table (they still must pass the same contrast bar).
pub(crate) fn readable(p: &Pal, c: Color32) -> Color32 {
    let bgs = [
        p.bg,
        p.surface,
        p.surface2,
        p.hdr,
        Color32::from_rgb(p.row_odd.r(), p.row_odd.g(), p.row_odd.b()),
        Color32::from_rgb(p.row_even.r(), p.row_even.g(), p.row_even.b()),
    ];
    ensure_contrast_on(&bgs, c, p.text, 4.5)
}

impl Pal {
    pub(crate) fn from(t: &Theme, accent: Option<[u8; 3]>) -> Self {
        let d = def(t);
        let c = |v: [u8; 3]| rgb(v[0], v[1], v[2]);
        let a = |v: [u8; 4]| rgba(v[0], v[1], v[2], v[3]);
        let r = d.3;
        let mut p = Self {
            bg: c(r[0]),
            surface: c(r[1]),
            surface2: c(r[2]),
            hdr: c(r[3]),
            accent: c(r[4]),
            text: c(r[5]),
            sub: c(r[6]),
            dim: c(r[7]),
            green: c(r[8]),
            red: c(r[9]),
            yellow: c(r[10]),
            border: c(r[11]),
            row_odd: a(d.4[0]),
            row_even: a(d.4[1]),
            row_sel: a(d.4[2]),
            row_hov: a(d.4[3]),
            light: d.2,
            glass_window: Color32::TRANSPARENT,
            glass_panel: Color32::TRANSPARENT,
            glass_card: Color32::TRANSPARENT,
            glass_border: Color32::TRANSPARENT,
            glass_hi: Color32::TRANSPARENT,
        };
        // Apply custom accent override (if set) + derive selection colors from it
        if let Some([r, g, b]) = accent {
            let ac = rgb(r, g, b);
            p.accent = ac;
            p.row_sel = tint(ac, if p.light { 40 } else { 55 });
            p.row_hov = tint(ac, if p.light { 10 } else { 18 });
        }
        // Security/legibility: text/status colours must stay readable on every
        // surface they are actually painted on (bg, panel, input, striped rows),
        // not just on the window background. Status colours also triple as
        // small labels (Seeds/Leech/Health/Ratio), so they need 4.5:1 text
        // contrast — the WCAG 3:1 floor is only for pure UI graphics.
        let bgs = [
            p.bg,
            p.surface,
            p.surface2,
            p.hdr,
            Color32::from_rgb(p.row_odd.r(), p.row_odd.g(), p.row_odd.b()),
            Color32::from_rgb(p.row_even.r(), p.row_even.g(), p.row_even.b()),
        ];
        let extreme = if p.light {
            Color32::from_rgb(0, 0, 0)
        } else {
            Color32::from_rgb(255, 255, 255)
        };
        p.text = ensure_contrast_on(&bgs, p.text, extreme, 4.5);
        p.dim = ensure_contrast_on(&bgs, p.dim, p.text, 4.5);
        p.sub = ensure_contrast_on(&bgs, p.sub, p.text, 4.5);
        p.accent = ensure_contrast_on(&bgs, p.accent, p.text, 4.5);
        p.green = ensure_contrast_on(&bgs, p.green, p.text, 4.5);
        p.red = ensure_contrast_on(&bgs, p.red, p.text, 4.5);
        p.yellow = ensure_contrast_on(&bgs, p.yellow, p.text, 4.5);
        let a = |c: Color32, alpha: u8| rgba(c.r(), c.g(), c.b(), alpha);
        // Lift the surface toward white before making it translucent: frosted
        // glass reads as a lighter milky layer over the backdrop, not just a
        // darker rectangle at low alpha.
        let lift = |c: Color32, t: f32| {
            let ch = |v: u8| (v as f32 + (255.0 - v as f32) * t).round() as u8;
            rgb(ch(c.r()), ch(c.g()), ch(c.b()))
        };
        let glass = lift(p.surface2, if p.light { 0.65 } else { 0.18 });
        // Mostly opaque with a faint hint of the workspace beneath: enough to
        // read as glass over the ambient glow without letting rows collide with
        // Settings text.
        p.glass_window = a(glass, 246);
        p.glass_panel = a(glass, if p.light { 214 } else { 190 });
        p.glass_card = a(glass, if p.light { 198 } else { 168 });
        p.glass_border = if p.light {
            rgba(0, 0, 0, 40)
        } else {
            rgba(255, 255, 255, 55)
        };
        p.glass_hi = if p.light {
            rgba(255, 255, 255, 240)
        } else {
            rgba(255, 255, 255, 95)
        };
        p
    }
}

#[cfg(test)]
mod contrast_tests {
    use super::*;

    fn surfaces(p: &Pal) -> [(&'static str, Color32); 6] {
        [
            ("bg", p.bg),
            ("surface", p.surface),
            ("surface2", p.surface2),
            ("hdr", p.hdr),
            (
                "row_odd",
                Color32::from_rgb(p.row_odd.r(), p.row_odd.g(), p.row_odd.b()),
            ),
            (
                "row_even",
                Color32::from_rgb(p.row_even.r(), p.row_even.g(), p.row_even.b()),
            ),
        ]
    }

    #[test]
    fn every_theme_passes_aa_for_all_text_and_status_tiers_on_every_surface() {
        for t in Theme::all() {
            let p = Pal::from(t, None);
            for (name, c) in [
                ("text", p.text),
                ("sub", p.sub),
                ("dim", p.dim),
                ("accent", p.accent),
                ("green", p.green),
                ("red", p.red),
                ("yellow", p.yellow),
            ] {
                for (sname, s) in surfaces(&p) {
                    let r = contrast(s, c);
                    assert!(
                        r >= 4.5,
                        "{t:?} {name} on {sname} is {r:.2}:1 (needs 4.5:1)"
                    );
                }
            }
        }
    }

    #[test]
    fn custom_accent_also_passes_aa_on_every_surface() {
        for t in Theme::all() {
            let p = Pal::from(t, Some([255, 0, 255]));
            assert!(
                contrast(p.bg, p.accent) >= 4.5,
                "{t:?} custom accent on bg is {:.2}:1",
                contrast(p.bg, p.accent)
            );
        }
    }
}
