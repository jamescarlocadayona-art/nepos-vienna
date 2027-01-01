extern crate alloc;

use core::cell::{Cell, RefCell};

use ab_glyph_rasterizer::{point, Rasterizer};

use super::{
    color::Color,
    drawing::draw_pixel,
    font::BasicFont,
    surface::RasterTarget,
    text::{Font, FontLineMetrics, Glyph, GlyphMetrics},
    GraphicsError,
};
use crate::desktop::theme::ThemeKind;

const INTER_DATA: &[u8] = include_bytes!("../../assets/fonts/inter/Inter[opsz,wght].ttf");
const OPEN_SANS_DATA: &[u8] =
    include_bytes!("../../assets/fonts/open-sans/OpenSans[wdth,wght].ttf");
const BASE_FONT_SIZE: u16 = 8;
const MIN_FONT_SIZE: u16 = 6;
const MAX_FONT_SIZE: u16 = 48;
const MAX_GLYPH_DIMENSION: usize = 64;
const GLYPH_CACHE_CAPACITY: usize = 128;
const GLYPH_CACHE_BUDGET: usize = 32 * 1024;
const MAX_REPORTED_AXES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontFamily {
    Inter,
    OpenSans,
    SystemSafe,
}

impl FontFamily {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Inter => "INTER",
            Self::OpenSans => "OPEN SANS",
            Self::SystemSafe => "BASIC",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontWeight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

impl FontWeight {
    pub const fn value(self) -> u16 {
        match self {
            Self::Regular => 400,
            Self::Medium => 500,
            Self::SemiBold => 600,
            Self::Bold => 700,
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Regular => Self::Medium,
            Self::Medium => Self::SemiBold,
            Self::SemiBold => Self::Bold,
            Self::Bold => Self::Regular,
        }
    }

    pub const fn from_value(value: u32) -> Option<Self> {
        match value {
            400 => Some(Self::Regular),
            500 => Some(Self::Medium),
            600 => Some(Self::SemiBold),
            700 => Some(Self::Bold),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FontProfile {
    pub primary: FontFamily,
    pub fallback: FontFamily,
    pub final_fallback: FontFamily,
}

impl FontProfile {
    pub const fn for_theme(theme: ThemeKind) -> Self {
        match theme {
            ThemeKind::Classic => Self {
                primary: FontFamily::OpenSans,
                fallback: FontFamily::Inter,
                final_fallback: FontFamily::SystemSafe,
            },
            ThemeKind::Aero | ThemeKind::Basic => Self {
                primary: FontFamily::Inter,
                fallback: FontFamily::OpenSans,
                final_fallback: FontFamily::SystemSafe,
            },
        }
    }

    const fn with_primary(primary: FontFamily) -> Self {
        match primary {
            FontFamily::Inter => Self {
                primary: FontFamily::Inter,
                fallback: FontFamily::OpenSans,
                final_fallback: FontFamily::SystemSafe,
            },
            FontFamily::OpenSans => Self {
                primary: FontFamily::OpenSans,
                fallback: FontFamily::Inter,
                final_fallback: FontFamily::SystemSafe,
            },
            FontFamily::SystemSafe => Self {
                primary: FontFamily::SystemSafe,
                fallback: FontFamily::Inter,
                final_fallback: FontFamily::SystemSafe,
            },
        }
    }

    pub const fn family_order(self) -> [FontFamily; 3] {
        [self.primary, self.fallback, self.final_fallback]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FontDataError {
    Missing,
    MalformedOpenType,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontAxis {
    pub tag: [u8; 4],
    pub minimum: f32,
    pub default: f32,
    pub maximum: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontDiagnostics {
    pub inter_loaded: bool,
    pub open_sans_loaded: bool,
    pub inter_error: Option<FontDataError>,
    pub open_sans_error: Option<FontDataError>,
    pub selected: FontFamily,
    pub weight: FontWeight,
    pub text_scale_percent: u16,
}

#[derive(Clone, Copy)]
struct FaceChoice<'a> {
    family: FontFamily,
    data: &'a [u8],
    glyph: ttf_parser::GlyphId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CacheKey {
    family: FontFamily,
    glyph: u16,
    size: u16,
    weight: FontWeight,
}

struct CachedGlyph {
    key: CacheKey,
    metrics: GlyphMetrics,
    pixels: alloc::vec::Vec<u8>,
    last_used: u64,
}

#[derive(Default)]
struct GlyphCache {
    entries: alloc::vec::Vec<CachedGlyph>,
    used_bytes: usize,
    clock: u64,
}

pub struct FontManager<'a> {
    inter: Option<&'a [u8]>,
    open_sans: Option<&'a [u8]>,
    inter_error: Option<FontDataError>,
    open_sans_error: Option<FontDataError>,
    theme: Cell<ThemeKind>,
    family_override: Cell<Option<FontFamily>>,
    weight: Cell<FontWeight>,
    text_scale_percent: Cell<u16>,
    cache: RefCell<GlyphCache>,
    rasterizer: RefCell<Rasterizer>,
}

impl FontManager<'static> {
    pub fn new(theme: ThemeKind) -> Self {
        Self::with_font_data(theme, Some(INTER_DATA), Some(OPEN_SANS_DATA))
    }
}

impl<'a> FontManager<'a> {
    pub fn with_font_data(
        theme: ThemeKind,
        inter: Option<&'a [u8]>,
        open_sans: Option<&'a [u8]>,
    ) -> Self {
        let (inter, inter_error) = validate_face(inter);
        let (open_sans, open_sans_error) = validate_face(open_sans);
        Self {
            inter,
            open_sans,
            inter_error,
            open_sans_error,
            theme: Cell::new(theme),
            family_override: Cell::new(None),
            weight: Cell::new(FontWeight::Regular),
            text_scale_percent: Cell::new(100),
            cache: RefCell::new(GlyphCache::default()),
            rasterizer: RefCell::new(Rasterizer::new(MAX_GLYPH_DIMENSION, MAX_GLYPH_DIMENSION)),
        }
    }

    pub fn set_theme(&self, theme: ThemeKind) {
        if self.theme.replace(theme) != theme {
            self.clear_cache();
        }
    }

    pub fn set_family_override(&self, family: Option<FontFamily>) {
        if self.family_override.replace(family) != family {
            self.clear_cache();
        }
    }

    pub fn set_weight(&self, weight: FontWeight) {
        if self.weight.replace(weight) != weight {
            self.clear_cache();
        }
    }

    pub fn set_text_scale(&self, percent: u16) {
        let percent = percent.clamp(80, 120);
        if self.text_scale_percent.replace(percent) != percent {
            self.clear_cache();
        }
    }

    pub fn reset(&self, theme: ThemeKind) {
        self.theme.set(theme);
        self.family_override.set(None);
        self.weight.set(FontWeight::Regular);
        self.text_scale_percent.set(100);
        self.clear_cache();
    }

    pub fn profile(&self) -> FontProfile {
        self.family_override
            .get()
            .map(FontProfile::with_primary)
            .unwrap_or_else(|| FontProfile::for_theme(self.theme.get()))
    }

    pub fn primary_family(&self) -> FontFamily {
        self.profile().primary
    }

    pub fn weight(&self) -> FontWeight {
        self.weight.get()
    }

    pub fn text_scale_percent(&self) -> u16 {
        self.text_scale_percent.get()
    }

    pub fn diagnostics(&self) -> FontDiagnostics {
        FontDiagnostics {
            inter_loaded: self.inter.is_some(),
            open_sans_loaded: self.open_sans.is_some(),
            inter_error: self.inter_error,
            open_sans_error: self.open_sans_error,
            selected: self.primary_family(),
            weight: self.weight(),
            text_scale_percent: self.text_scale_percent(),
        }
    }

    pub fn axes(&self, family: FontFamily) -> [Option<FontAxis>; MAX_REPORTED_AXES] {
        let mut reported = [None; MAX_REPORTED_AXES];
        let Some(data) = self.data_for(family) else {
            return reported;
        };
        let Ok(face) = ttf_parser::Face::parse(data, 0) else {
            return reported;
        };
        let axes = face.variation_axes();
        for (index, axis) in axes.into_iter().take(MAX_REPORTED_AXES).enumerate() {
            reported[index] = Some(FontAxis {
                tag: axis.tag.to_bytes(),
                minimum: axis.min_value,
                default: axis.def_value,
                maximum: axis.max_value,
            });
        }
        reported
    }

    pub fn family_for_character(&self, character: char) -> FontFamily {
        self.resolve_character(character, self.default_size())
            .map(|choice| choice.family)
            .unwrap_or(FontFamily::SystemSafe)
    }

    pub fn supports_character(&self, character: char) -> bool {
        self.resolve_character(character, self.default_size())
            .is_some()
            || BasicFont.glyph(character).is_some()
    }

    pub fn cached_glyph_count(&self) -> usize {
        self.cache.borrow().entries.len()
    }

    fn clear_cache(&self) {
        let mut cache = self.cache.borrow_mut();
        cache.entries.clear();
        cache.used_bytes = 0;
        cache.clock = 0;
    }

    fn data_for(&self, family: FontFamily) -> Option<&'a [u8]> {
        match family {
            FontFamily::Inter => self.inter,
            FontFamily::OpenSans => self.open_sans,
            FontFamily::SystemSafe => None,
        }
    }

    fn resolve_character(&self, character: char, size: u16) -> Option<FaceChoice<'a>> {
        let profile = self.profile();
        for family in profile.family_order() {
            let Some(data) = self.data_for(family) else {
                continue;
            };
            let Ok(mut face) = ttf_parser::Face::parse(data, 0) else {
                continue;
            };
            self.configure_face(&mut face, size);
            if let Some(glyph) = face.glyph_index(character) {
                return Some(FaceChoice {
                    family,
                    data,
                    glyph,
                });
            }
        }
        None
    }

    fn configure_face(&self, face: &mut ttf_parser::Face<'_>, size: u16) {
        let axes = face.variation_axes();
        for axis in axes {
            let tag = axis.tag.to_bytes();
            let target = if tag == *b"wght" {
                Some(self.weight.get().value() as f32)
            } else if tag == *b"wdth" {
                Some(100.0)
            } else if tag == *b"opsz" {
                Some(size as f32)
            } else {
                None
            };
            if let Some(value) = target {
                let clamped = value.clamp(axis.min_value, axis.max_value);
                let _ = face.set_variation(axis.tag, clamped);
            }
        }
    }

    fn metrics_for(
        &self,
        face: &ttf_parser::Face<'_>,
        glyph: ttf_parser::GlyphId,
        size: u16,
    ) -> GlyphMetrics {
        let scale = size as f32 / face.units_per_em() as f32;
        let advance = face.glyph_hor_advance(glyph).unwrap_or(0) as f32 * scale;
        let Some(bounds) = face.glyph_bounding_box(glyph) else {
            return GlyphMetrics {
                width: 0,
                height: 0,
                bearing_x: 0,
                bearing_y: 0,
                advance: round_u16(advance),
            };
        };
        GlyphMetrics {
            width: ceil_u16((bounds.x_max - bounds.x_min).max(0) as f32 * scale),
            height: ceil_u16((bounds.y_max - bounds.y_min).max(0) as f32 * scale),
            bearing_x: round_i16(bounds.x_min as f32 * scale),
            bearing_y: round_i16(bounds.y_max as f32 * scale),
            advance: round_u16(advance),
        }
    }

    fn draw_cached_glyph<T: RasterTarget>(
        &self,
        target: &mut T,
        key: CacheKey,
        x: i32,
        baseline: i32,
        color: Color,
    ) -> Result<Option<GlyphMetrics>, GraphicsError> {
        let mut cache = self.cache.borrow_mut();
        cache.clock = cache.clock.saturating_add(1);
        let now = cache.clock;
        let Some(entry) = cache.entries.iter_mut().find(|entry| entry.key == key) else {
            return Ok(None);
        };
        entry.last_used = now;
        let metrics = entry.metrics;
        draw_coverage_bitmap(target, &entry.pixels, metrics, x, baseline, color)?;
        Ok(Some(metrics))
    }

    fn store_cached_glyph(&self, key: CacheKey, metrics: GlyphMetrics, pixels: &[u8]) {
        if pixels.is_empty() || pixels.len() > GLYPH_CACHE_BUDGET {
            return;
        }
        let mut cache = self.cache.borrow_mut();
        if cache.entries.try_reserve(1).is_err() {
            return;
        }
        while cache.entries.len() >= GLYPH_CACHE_CAPACITY
            || cache.used_bytes.saturating_add(pixels.len()) > GLYPH_CACHE_BUDGET
        {
            let Some((index, _)) = cache
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.last_used)
            else {
                break;
            };
            let removed = cache.entries.remove(index);
            cache.used_bytes = cache.used_bytes.saturating_sub(removed.pixels.len());
        }
        let mut bitmap = alloc::vec::Vec::new();
        if bitmap.try_reserve_exact(pixels.len()).is_err() {
            return;
        }
        bitmap.extend_from_slice(pixels);
        cache.clock = cache.clock.saturating_add(1);
        let last_used = cache.clock;
        cache.used_bytes = cache.used_bytes.saturating_add(bitmap.len());
        cache.entries.push(CachedGlyph {
            key,
            metrics,
            pixels: bitmap,
            last_used,
        });
    }
}

fn validate_face(data: Option<&[u8]>) -> (Option<&[u8]>, Option<FontDataError>) {
    match data {
        Some(data) if ttf_parser::Face::parse(data, 0).is_ok() => (Some(data), None),
        Some(_) => (None, Some(FontDataError::MalformedOpenType)),
        None => (None, Some(FontDataError::Missing)),
    }
}

impl Font for FontManager<'_> {
    fn line_height(&self) -> u16 {
        self.line_metrics(self.default_size()).line_height()
    }

    fn glyph(&self, character: char) -> Option<Glyph<'_>> {
        BasicFont.glyph(character).or_else(|| BasicFont.glyph('?'))
    }

    fn default_size(&self) -> u16 {
        (BASE_FONT_SIZE as u32 * self.text_scale_percent() as u32 / 100)
            .clamp(MIN_FONT_SIZE as u32, MAX_FONT_SIZE as u32) as u16
    }

    fn line_metrics(&self, size: u16) -> FontLineMetrics {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        for family in self.profile().family_order() {
            let Some(data) = self.data_for(family) else {
                continue;
            };
            let Ok(mut face) = ttf_parser::Face::parse(data, 0) else {
                continue;
            };
            self.configure_face(&mut face, size);
            let scale = size as f32 / face.units_per_em() as f32;
            let ascent = round_i16(face.ascender() as f32 * scale).max(1);
            let descent = round_i16(face.descender() as f32 * scale).min(0);
            let line_gap = round_u16(face.line_gap().max(0) as f32 * scale);
            return FontLineMetrics {
                ascent,
                descent,
                line_gap,
            };
        }
        FontLineMetrics {
            ascent: size.min(7) as i16,
            descent: 0,
            line_gap: 1,
        }
    }

    fn glyph_metrics(&self, character: char, size: u16) -> Option<GlyphMetrics> {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        let Some(choice) = self.resolve_character(character, size) else {
            let fallback = BasicFont
                .glyph(character)
                .or_else(|| BasicFont.glyph('?'))?;
            let scale = size.max(1) as u32;
            return Some(GlyphMetrics {
                width: (fallback.width as u32 * scale / BASE_FONT_SIZE as u32) as u16,
                height: (fallback.height as u32 * scale / BASE_FONT_SIZE as u32) as u16,
                bearing_x: 0,
                bearing_y: (fallback.height as u32 * scale / BASE_FONT_SIZE as u32) as i16,
                advance: (fallback.advance as u32 * scale / BASE_FONT_SIZE as u32) as u16,
            });
        };
        let mut face = ttf_parser::Face::parse(choice.data, 0).ok()?;
        self.configure_face(&mut face, size);
        Some(self.metrics_for(&face, choice.glyph, size))
    }

    fn kerning(&self, left: char, right: char, size: u16) -> i16 {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        for family in self.profile().family_order() {
            let Some(data) = self.data_for(family) else {
                continue;
            };
            let Ok(mut face) = ttf_parser::Face::parse(data, 0) else {
                continue;
            };
            self.configure_face(&mut face, size);
            let (Some(left_glyph), Some(right_glyph)) =
                (face.glyph_index(left), face.glyph_index(right))
            else {
                continue;
            };
            let Some(kern) = face.tables().kern else {
                continue;
            };
            let value = kern
                .subtables
                .into_iter()
                .filter(|table| table.horizontal && !table.has_cross_stream)
                .find_map(|table| table.glyphs_kerning(left_glyph, right_glyph))
                .unwrap_or(0);
            let scale = size as f32 / face.units_per_em() as f32;
            return round_i16(value as f32 * scale);
        }
        0
    }

    fn draw_glyph<T: RasterTarget>(
        &self,
        target: &mut T,
        character: char,
        x: i32,
        baseline: i32,
        color: Color,
        size: u16,
    ) -> Result<GlyphMetrics, GraphicsError> {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        let Some(choice) = self.resolve_character(character, size) else {
            let fallback = BasicFont.glyph(character).or_else(|| BasicFont.glyph('?'));
            let Some(glyph) = fallback else {
                return Err(GraphicsError::MissingGlyph(character));
            };
            let metrics = self
                .glyph_metrics(character, size)
                .ok_or(GraphicsError::MissingGlyph(character))?;
            for gy in 0..metrics.height {
                for gx in 0..metrics.width {
                    let source_x =
                        gx as usize * glyph.width as usize / metrics.width.max(1) as usize;
                    let source_y =
                        gy as usize * glyph.height as usize / metrics.height.max(1) as usize;
                    let byte_index = source_y * (glyph.width as usize).div_ceil(8) + source_x / 8;
                    if glyph.bitmap[byte_index] & (0x80 >> (source_x % 8)) == 0 {
                        continue;
                    }
                    draw_pixel(
                        target,
                        x.saturating_add(gx as i32),
                        baseline
                            .saturating_sub(metrics.bearing_y as i32)
                            .saturating_add(gy as i32),
                        color,
                    )?;
                }
            }
            return Ok(metrics);
        };
        let key = CacheKey {
            family: choice.family,
            glyph: choice.glyph.0,
            size,
            weight: self.weight(),
        };
        if let Some(metrics) = self.draw_cached_glyph(target, key, x, baseline, color)? {
            return Ok(metrics);
        }
        let mut face =
            ttf_parser::Face::parse(choice.data, 0).map_err(|_| GraphicsError::InvalidBuffer)?;
        self.configure_face(&mut face, size);
        let metrics = self.metrics_for(&face, choice.glyph, size);
        if metrics.width == 0 || metrics.height == 0 {
            return Ok(metrics);
        }
        let width = metrics.width as usize;
        let height = metrics.height as usize;
        if width > MAX_GLYPH_DIMENSION || height > MAX_GLYPH_DIMENSION {
            return Err(GraphicsError::InvalidGeometry);
        }
        let Some(bounds) = face.glyph_bounding_box(choice.glyph) else {
            return Ok(metrics);
        };
        let scale = size as f32 / face.units_per_em() as f32;
        let mut rasterizer = self.rasterizer.borrow_mut();
        rasterizer.reset(width, height);
        let mut outline = OutlineRasterizer {
            rasterizer: &mut rasterizer,
            scale,
            min_x: bounds.x_min as f32,
            max_y: bounds.y_max as f32,
            current: point(0.0, 0.0),
            start: point(0.0, 0.0),
            has_current: false,
        };
        if face.outline_glyph(choice.glyph, &mut outline).is_none() {
            return Ok(metrics);
        }
        let required = width
            .checked_mul(height)
            .ok_or(GraphicsError::InvalidGeometry)?;
        let mut bitmap = alloc::vec::Vec::new();
        let cacheable = bitmap.try_reserve_exact(required).is_ok();
        if cacheable {
            bitmap.resize(required, 0);
        }
        let mut draw_error = None;
        rasterizer.for_each_pixel(|index, coverage| {
            let alpha = (coverage.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            if cacheable {
                bitmap[index] = alpha;
            } else if alpha > 0 {
                let gx = index % width;
                let gy = index / width;
                let pixel_x = x
                    .saturating_add(metrics.bearing_x as i32)
                    .saturating_add(gx as i32);
                let pixel_y = baseline
                    .saturating_sub(metrics.bearing_y as i32)
                    .saturating_add(gy as i32);
                let blended = Color::rgba(color.red, color.green, color.blue, alpha);
                if let Err(error) = draw_pixel(target, pixel_x, pixel_y, blended) {
                    draw_error = Some(error);
                }
            }
        });
        drop(rasterizer);
        if let Some(error) = draw_error {
            return Err(error);
        }
        if cacheable {
            draw_coverage_bitmap(target, &bitmap, metrics, x, baseline, color)?;
            self.store_cached_glyph(key, metrics, &bitmap);
        }
        Ok(metrics)
    }
}

struct OutlineRasterizer<'a> {
    rasterizer: &'a mut Rasterizer,
    scale: f32,
    min_x: f32,
    max_y: f32,
    current: ab_glyph_rasterizer::Point,
    start: ab_glyph_rasterizer::Point,
    has_current: bool,
}

impl OutlineRasterizer<'_> {
    fn point(&self, x: f32, y: f32) -> ab_glyph_rasterizer::Point {
        point((x - self.min_x) * self.scale, (self.max_y - y) * self.scale)
    }
}

impl ttf_parser::OutlineBuilder for OutlineRasterizer<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.current = self.point(x, y);
        self.start = self.current;
        self.has_current = true;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if self.has_current {
            let next = self.point(x, y);
            self.rasterizer.draw_line(self.current, next);
            self.current = next;
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        if self.has_current {
            let control = self.point(x1, y1);
            let next = self.point(x, y);
            self.rasterizer.draw_quad(self.current, control, next);
            self.current = next;
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        if self.has_current {
            let control1 = self.point(x1, y1);
            let control2 = self.point(x2, y2);
            let next = self.point(x, y);
            self.rasterizer
                .draw_cubic(self.current, control1, control2, next);
            self.current = next;
        }
    }

    fn close(&mut self) {
        if self.has_current {
            self.rasterizer.draw_line(self.current, self.start);
            self.current = self.start;
        }
    }
}

fn draw_coverage_bitmap<T: RasterTarget>(
    target: &mut T,
    pixels: &[u8],
    metrics: GlyphMetrics,
    x: i32,
    baseline: i32,
    color: Color,
) -> Result<(), GraphicsError> {
    let required = (metrics.width as usize)
        .checked_mul(metrics.height as usize)
        .ok_or(GraphicsError::InvalidGeometry)?;
    if pixels.len() < required {
        return Err(GraphicsError::InvalidBuffer);
    }
    for (index, alpha) in pixels[..required].iter().copied().enumerate() {
        if alpha == 0 {
            continue;
        }
        let gx = index % metrics.width as usize;
        let gy = index / metrics.width as usize;
        draw_pixel(
            target,
            x.saturating_add(metrics.bearing_x as i32)
                .saturating_add(gx as i32),
            baseline
                .saturating_sub(metrics.bearing_y as i32)
                .saturating_add(gy as i32),
            Color::rgba(color.red, color.green, color.blue, alpha),
        )?;
    }
    Ok(())
}

fn round_u16(value: f32) -> u16 {
    if !value.is_finite() || value <= 0.0 {
        0
    } else {
        (value + 0.5).min(u16::MAX as f32) as u16
    }
}

fn ceil_u16(value: f32) -> u16 {
    if !value.is_finite() || value <= 0.0 {
        0
    } else if value >= u16::MAX as f32 {
        u16::MAX
    } else {
        let truncated = value as u16;
        if (truncated as f32) < value {
            truncated + 1
        } else {
            truncated
        }
    }
}

fn round_i16(value: f32) -> i16 {
    if !value.is_finite() {
        0
    } else if value >= 0.0 {
        (value + 0.5).min(i16::MAX as f32) as i16
    } else {
        (value - 0.5).max(i16::MIN as f32) as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{color::PixelFormat, surface::Surface, text::measure_text};

    #[test]
    fn bundled_fonts_parse_with_variable_axes_and_metrics() {
        let modern = FontManager::new(ThemeKind::Aero);
        let classic = FontManager::new(ThemeKind::Classic);
        assert!(modern.diagnostics().inter_loaded);
        assert!(modern.diagnostics().open_sans_loaded);
        assert!(modern.axes(FontFamily::Inter).iter().flatten().any(|axis| {
            axis.tag == *b"wght" && axis.minimum <= 400.0 && axis.maximum >= 700.0
        }));
        assert!(classic
            .axes(FontFamily::OpenSans)
            .iter()
            .flatten()
            .any(|axis| {
                axis.tag == *b"wght" && axis.minimum <= 400.0 && axis.maximum >= 700.0
            }));
        assert!(modern
            .axes(FontFamily::Inter)
            .iter()
            .flatten()
            .any(|axis| axis.tag == *b"opsz"));
        assert!(classic
            .axes(FontFamily::OpenSans)
            .iter()
            .flatten()
            .any(|axis| axis.tag == *b"wdth"));
        assert_eq!(modern.family_for_character('A'), FontFamily::Inter);
        assert_eq!(classic.family_for_character('A'), FontFamily::OpenSans);
        assert_eq!(modern.family_for_character('é'), FontFamily::Inter);
        assert!(modern.glyph_metrics('A', 12).unwrap().advance > 0);
    }

    #[test]
    fn missing_faces_and_missing_characters_use_the_next_safe_fallback() {
        let open_sans = include_bytes!("../../assets/fonts/open-sans/OpenSans[wdth,wght].ttf");
        let manager = FontManager::with_font_data(ThemeKind::Aero, None, Some(open_sans));
        assert!(!manager.diagnostics().inter_loaded);
        assert_eq!(manager.family_for_character('A'), FontFamily::OpenSans);
        assert_eq!(
            manager.family_for_character('\u{10ffff}'),
            FontFamily::SystemSafe
        );
        assert!(manager.glyph_metrics('\u{10ffff}', 8).is_some());

        let malformed = FontManager::with_font_data(ThemeKind::Aero, Some(b"bad"), None);
        assert!(!malformed.diagnostics().inter_loaded);
        assert_eq!(
            malformed.diagnostics().inter_error,
            Some(FontDataError::MalformedOpenType)
        );
        assert_eq!(
            malformed.diagnostics().open_sans_error,
            Some(FontDataError::Missing)
        );
        assert!(malformed.supports_character('A'));

        let classic_without_open_sans =
            FontManager::with_font_data(ThemeKind::Classic, Some(INTER_DATA), None);
        assert_eq!(
            classic_without_open_sans.family_for_character('A'),
            FontFamily::Inter
        );
    }

    #[test]
    fn variable_weight_scaling_and_measurement_are_applied() {
        let manager = FontManager::new(ThemeKind::Aero);
        let regular_width = measure_text(&manager, "Typography").unwrap();
        let regular_height = manager.line_height();
        manager.set_weight(FontWeight::Bold);
        manager.set_text_scale(120);
        let larger_width = measure_text(&manager, "Typography").unwrap();
        assert!(larger_width > regular_width);
        assert!(manager.line_height() > regular_height);
        assert_eq!(manager.weight(), FontWeight::Bold);
        assert_eq!(manager.text_scale_percent(), 120);
    }

    #[test]
    fn rasterizes_antialiased_glyphs_and_reuses_cached_coverage() {
        let manager = FontManager::new(ThemeKind::Aero);
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0; 32 * 24 * 4];
        let mut surface = Surface::new(&mut bytes, 32, 24, 32 * 4, format).unwrap();
        manager
            .draw_glyph(&mut surface, 'A', 2, 18, Color::WHITE, 12)
            .unwrap();
        assert!(manager.cached_glyph_count() > 0);
        let first = surface.read_pixel(2, 8).unwrap();
        manager
            .draw_glyph(&mut surface, 'A', 2, 18, Color::WHITE, 12)
            .unwrap();
        assert_eq!(surface.read_pixel(2, 8), Ok(first));
        let mut has_coverage = false;
        for y in 0..24 {
            for x in 0..32 {
                let pixel = surface.read_pixel(x, y).unwrap();
                has_coverage |= pixel != Color::BLACK && pixel != Color::WHITE;
            }
        }
        assert!(has_coverage);
    }

    #[test]
    fn rasterizes_open_sans_glyphs_for_the_classic_theme() {
        let manager = FontManager::new(ThemeKind::Classic);
        assert_eq!(manager.family_for_character('A'), FontFamily::OpenSans);
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0; 32 * 24 * 4];
        let mut surface = Surface::new(&mut bytes, 32, 24, 32 * 4, format).unwrap();
        manager
            .draw_glyph(&mut surface, 'A', 2, 18, Color::WHITE, 12)
            .unwrap();
        assert!(manager.cached_glyph_count() > 0);
        assert!((0..24).any(|y| {
            (0..32).any(|x| {
                let pixel = surface.read_pixel(x, y).unwrap();
                pixel != Color::BLACK && pixel != Color::WHITE
            })
        }));
    }

    #[test]
    fn variable_weight_changes_the_rendered_outline() {
        let regular = FontManager::new(ThemeKind::Aero);
        let bold = FontManager::new(ThemeKind::Aero);
        bold.set_weight(FontWeight::Bold);
        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut regular_bytes = [0; 24 * 24 * 4];
        let mut bold_bytes = [0; 24 * 24 * 4];
        let mut regular_surface = Surface::new(&mut regular_bytes, 24, 24, 24 * 4, format).unwrap();
        let mut bold_surface = Surface::new(&mut bold_bytes, 24, 24, 24 * 4, format).unwrap();
        regular
            .draw_glyph(&mut regular_surface, 'A', 2, 18, Color::WHITE, 14)
            .unwrap();
        bold.draw_glyph(&mut bold_surface, 'A', 2, 18, Color::WHITE, 14)
            .unwrap();
        drop(regular_surface);
        drop(bold_surface);
        assert_ne!(regular_bytes, bold_bytes);
    }

    #[test]
    fn invalid_font_data_is_not_registered() {
        let manager = FontManager::with_font_data(ThemeKind::Aero, Some(&[0; 12]), None);
        assert!(!manager.diagnostics().inter_loaded);
        assert_eq!(manager.family_for_character('A'), FontFamily::SystemSafe);
    }
}
