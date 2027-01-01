//! System-font loading, glyph atlas and word wrap for the overlay.
//!
//! Fonts are read from the operating system at run time and never shipped with the game.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont, point};

pub(crate) const ATLAS_SIZE: u32 = 2048;
/// Horizontal sub-pixel positions kept per glyph, for even letter spacing at small sizes.
const SUBPIXEL_STEPS: u8 = 4;
/// Letters every accepted font must contain.
const REQUIRED_CHARS: &str = "AzАяІіЇїЄєҐґ’—";

/// What a piece of text is for. Story text is a book serif, labels are a plain sans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FontRole {
    Story,
    StoryBold,
    Label,
    LabelBold,
}

const ROLES: [FontRole; 4] = [
    FontRole::Story,
    FontRole::StoryBold,
    FontRole::Label,
    FontRole::LabelBold,
];

impl FontRole {
    fn candidates(self) -> &'static [&'static str] {
        match self {
            FontRole::Story => &[
                "georgia.ttf",
                "constan.ttf",
                "pala.ttf",
                "times.ttf",
                "Supplemental/Georgia.ttf",
                "Supplemental/Times New Roman.ttf",
                "truetype/noto/NotoSerif-Regular.ttf",
                "noto/NotoSerif-Regular.ttf",
                "truetype/liberation/LiberationSerif-Regular.ttf",
                "liberation/LiberationSerif-Regular.ttf",
                "truetype/dejavu/DejaVuSerif.ttf",
                "TTF/DejaVuSerif.ttf",
                "dejavu-serif-fonts/DejaVuSerif.ttf",
            ],
            FontRole::StoryBold => &[
                "georgiab.ttf",
                "constanb.ttf",
                "palab.ttf",
                "timesbd.ttf",
                "Supplemental/Georgia Bold.ttf",
                "Supplemental/Times New Roman Bold.ttf",
                "truetype/noto/NotoSerif-Bold.ttf",
                "noto/NotoSerif-Bold.ttf",
                "truetype/liberation/LiberationSerif-Bold.ttf",
                "liberation/LiberationSerif-Bold.ttf",
                "truetype/dejavu/DejaVuSerif-Bold.ttf",
                "TTF/DejaVuSerif-Bold.ttf",
                "dejavu-serif-fonts/DejaVuSerif-Bold.ttf",
            ],
            FontRole::Label => &[
                "segoeui.ttf",
                "tahoma.ttf",
                "arial.ttf",
                "Supplemental/Arial.ttf",
                "truetype/noto/NotoSans-Regular.ttf",
                "noto/NotoSans-Regular.ttf",
                "truetype/liberation/LiberationSans-Regular.ttf",
                "liberation/LiberationSans-Regular.ttf",
                "truetype/dejavu/DejaVuSans.ttf",
                "TTF/DejaVuSans.ttf",
                "dejavu-sans-fonts/DejaVuSans.ttf",
            ],
            FontRole::LabelBold => &[
                "seguisb.ttf",
                "segoeuib.ttf",
                "tahomabd.ttf",
                "arialbd.ttf",
                "Supplemental/Arial Bold.ttf",
                "truetype/noto/NotoSans-Bold.ttf",
                "noto/NotoSans-Bold.ttf",
                "truetype/liberation/LiberationSans-Bold.ttf",
                "liberation/LiberationSans-Bold.ttf",
                "truetype/dejavu/DejaVuSans-Bold.ttf",
                "TTF/DejaVuSans-Bold.ttf",
                "dejavu-sans-fonts/DejaVuSans-Bold.ttf",
            ],
        }
    }
}

fn font_dirs() -> Vec<PathBuf> {
    if cfg!(windows) {
        let root = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
        vec![PathBuf::from(root).join("Fonts")]
    } else if cfg!(target_os = "macos") {
        vec!["/System/Library/Fonts".into(), "/Library/Fonts".into()]
    } else {
        vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into()]
    }
}

fn load_role(role: FontRole, dirs: &[PathBuf]) -> Option<FontVec> {
    role.candidates().iter().find_map(|file| {
        dirs.iter().find_map(|dir| {
            let font = FontVec::try_from_vec(std::fs::read(dir.join(file)).ok()?).ok()?;
            REQUIRED_CHARS
                .chars()
                .all(|c| font.glyph_id(c) != GlyphId(0))
                .then_some(font)
        })
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct GlyphKey {
    font: u8,
    glyph: u16,
    size_px: u16,
    subpixel: u8,
}

/// Where a rasterized glyph lives in the atlas, and where it sits relative to the pen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AtlasGlyph {
    pub(crate) atlas: [u32; 4],
    pub(crate) offset: [f32; 2],
}

/// Coverage bitmap filled shelf by shelf.
struct Atlas {
    pixels: Vec<u8>,
    glyphs: BTreeMap<GlyphKey, Option<AtlasGlyph>>,
    pen: [u32; 2],
    shelf_height: u32,
    overflowed: bool,
    dirty: bool,
}

impl Atlas {
    fn new() -> Self {
        Self {
            pixels: vec![0; (ATLAS_SIZE * ATLAS_SIZE) as usize],
            glyphs: BTreeMap::new(),
            pen: [1, 1],
            shelf_height: 0,
            overflowed: false,
            dirty: true,
        }
    }

    fn allocate(&mut self, w: u32, h: u32) -> Option<[u32; 2]> {
        if self.pen[0] + w + 1 > ATLAS_SIZE {
            self.pen = [1, self.pen[1] + self.shelf_height + 1];
            self.shelf_height = 0;
        }
        if w + 2 > ATLAS_SIZE || self.pen[1] + h + 1 > ATLAS_SIZE {
            self.overflowed = true;
            return None;
        }
        let at = self.pen;
        self.pen[0] += w + 1;
        self.shelf_height = self.shelf_height.max(h);
        Some(at)
    }
}

/// Loaded fonts plus their glyph atlas.
pub(crate) struct TextEngine {
    fonts: Vec<(FontRole, FontVec)>,
    atlas: Atlas,
    missing: BTreeSet<char>,
}

impl TextEngine {
    pub(crate) fn from_system() -> Self {
        let dirs = font_dirs();
        let fonts: Vec<_> = ROLES
            .into_iter()
            .filter_map(|role| Some((role, load_role(role, &dirs)?)))
            .collect();
        if fonts.is_empty() {
            eprintln!(
                "[ui] no usable font with Cyrillic found in {dirs:?}; the game runs without on-screen text"
            );
        }
        Self { fonts, atlas: Atlas::new(), missing: BTreeSet::new() }
    }

    /// Characters that no loaded font could draw.
    pub(crate) fn missing_chars(&self) -> &BTreeSet<char> {
        &self.missing
    }

    /// Font for `role`: an exact match, the same family in another weight, or anything loaded.
    fn font_index(&self, role: FontRole) -> Option<usize> {
        let family = |r: FontRole| matches!(r, FontRole::Story | FontRole::StoryBold);
        self.fonts
            .iter()
            .position(|(r, _)| *r == role)
            .or_else(|| self.fonts.iter().position(|(r, _)| family(*r) == family(role)))
            .or(if self.fonts.is_empty() { None } else { Some(0) })
    }

    fn scale(font: &FontVec, em_px: f32) -> PxScale {
        let units = font.units_per_em().unwrap_or(1000.0);
        PxScale::from(em_px * font.height_unscaled() / units)
    }

    /// Calls `emit(font, glyph, size, pen_x)` for each character and returns the total advance.
    fn walk(&self, role: FontRole, em_px: f32, text: &str, mut emit: impl FnMut(usize, GlyphId, char, f32)) -> f32 {
        let Some(main) = self.font_index(role) else {
            return 0.0;
        };
        let mut x = 0.0;
        let mut previous: Option<(usize, GlyphId)> = None;
        for ch in text.chars() {
            let mut index = main;
            let mut glyph = self.fonts[main].1.glyph_id(ch);
            if glyph == GlyphId(0)
                && let Some((i, g)) = self.fonts.iter().enumerate().find_map(|(i, (_, f))| {
                    let g = f.glyph_id(ch);
                    (g != GlyphId(0)).then_some((i, g))
                })
            {
                (index, glyph) = (i, g);
            }
            let font = &self.fonts[index].1;
            let scaled = font.as_scaled(Self::scale(font, em_px));
            if let Some((prev_index, prev)) = previous
                && prev_index == index
            {
                x += scaled.kern(prev, glyph);
            }
            emit(index, glyph, ch, x);
            x += scaled.h_advance(glyph);
            previous = Some((index, glyph));
        }
        x
    }

    pub(crate) fn measure(&self, role: FontRole, em_px: f32, text: &str) -> f32 {
        self.walk(role, em_px.round(), text, |_, _, _, _| {})
    }

    /// Rasterizes `text` as needed and calls `emit(glyph, x, y)` with whole-pixel positions.
    pub(crate) fn layout(
        &mut self,
        role: FontRole,
        em_px: f32,
        origin: [f32; 2],
        text: &str,
        mut emit: impl FnMut(AtlasGlyph, [f32; 2]),
    ) -> f32 {
        let em_px = em_px.round().clamp(1.0, 400.0);
        let mut run = Vec::with_capacity(text.len());
        let width = self.walk(role, em_px, text, |font, glyph, ch, x| run.push((font, glyph, ch, x)));
        let baseline = origin[1].round();
        for (font, glyph, ch, x) in run {
            if glyph == GlyphId(0) && !ch.is_control() {
                self.missing.insert(ch);
            }
            let pen = origin[0] + x;
            let mut whole = pen.floor();
            let mut subpixel = ((pen - whole) * SUBPIXEL_STEPS as f32).round() as u8;
            if subpixel == SUBPIXEL_STEPS {
                whole += 1.0;
                subpixel = 0;
            }
            let key = GlyphKey {
                font: font as u8,
                glyph: glyph.0,
                size_px: em_px as u16,
                subpixel,
            };
            if let Some(placed) = self.rasterize(key) {
                emit(placed, [whole + placed.offset[0], baseline + placed.offset[1]]);
            }
        }
        width
    }

    fn rasterize(&mut self, key: GlyphKey) -> Option<AtlasGlyph> {
        if let Some(done) = self.atlas.glyphs.get(&key) {
            return *done;
        }
        let font = &self.fonts[key.font as usize].1;
        let glyph = GlyphId(key.glyph).with_scale_and_position(
            Self::scale(font, key.size_px as f32),
            point(key.subpixel as f32 / SUBPIXEL_STEPS as f32, 0.0),
        );
        let placed = font.outline_glyph(glyph).and_then(|outline| {
            let bounds = outline.px_bounds();
            let (w, h) = (bounds.width().ceil() as u32, bounds.height().ceil() as u32);
            let [ax, ay] = self.atlas.allocate(w, h)?;
            outline.draw(|px, py, coverage| {
                if px < w && py < h {
                    let at = ((ay + py) * ATLAS_SIZE + ax + px) as usize;
                    self.atlas.pixels[at] = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            });
            self.atlas.dirty = true;
            Some(AtlasGlyph {
                atlas: [ax, ay, w, h],
                offset: [bounds.min.x, bounds.min.y],
            })
        });
        if !self.atlas.overflowed {
            self.atlas.glyphs.insert(key, placed);
        }
        placed
    }

    /// Clears the atlas if it ran out of room (after resizing, say). The frame must then be laid out again.
    pub(crate) fn reset_if_overflowed(&mut self) -> bool {
        if self.atlas.overflowed {
            self.atlas = Atlas::new();
            return true;
        }
        false
    }

    /// Atlas pixels, if they changed since the last call.
    pub(crate) fn take_dirty_pixels(&mut self) -> Option<&[u8]> {
        std::mem::take(&mut self.atlas.dirty).then_some(self.atlas.pixels.as_slice())
    }

    pub(crate) fn wrap(&self, role: FontRole, em_px: f32, max_width: f32, text: &str) -> Vec<String> {
        wrap_with(text, max_width, |s| self.measure(role, em_px, s))
    }
}

/// Breaks `text` at spaces and line feeds so no line is wider than `max_width`.
/// A single word that is too wide is broken between letters.
fn wrap_with(text: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ').filter(|w| !w.is_empty()) {
            let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if measure(&candidate) <= max_width {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            for ch in word.chars() {
                line.push(ch);
                if line.chars().count() > 1 && measure(&line) > max_width {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, ch.to_string()));
                }
            }
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn wrap_keeps_every_word_and_respects_width() {
        let text = "Ранок на Рубежі: латаний бетон, теплий попіл і юшка";
        let lines = wrap_with(text, 14.0, letters);
        assert!(lines.iter().all(|l| letters(l) <= 14.0), "{lines:?}");
        assert_eq!(lines.join(" "), text);
    }

    #[test]
    fn wrap_breaks_oversized_words_and_keeps_line_feeds() {
        assert_eq!(wrap_with("abcdefgh", 3.0, letters), ["abc", "def", "gh"]);
        assert_eq!(wrap_with("a\nb", 9.0, letters), ["a", "b"]);
    }

    #[test]
    fn atlas_reports_overflow_instead_of_overlapping() {
        let mut atlas = Atlas::new();
        let mut placed = 0;
        while atlas.allocate(500, 500).is_some() {
            placed += 1;
        }
        assert_eq!(placed, 16);
        assert!(atlas.overflowed);
    }
}
