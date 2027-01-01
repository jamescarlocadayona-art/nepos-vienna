pub const CURSOR_MAX_SIZE: usize = 64;
pub const CURSOR_PIXEL_COUNT: usize = CURSOR_MAX_SIZE * CURSOR_MAX_SIZE;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorError {
    TooShort,
    InvalidSignature,
    InvalidCount,
    InvalidEntry,
    InvalidOffset,
    InvalidDimensions,
    InvalidHotspot,
    UnsupportedDib,
    InvalidDocument,
    ExternalResource,
    ScriptRejected,
    DocumentTooLarge,
    InvalidSvgSize,
    CapacityReached,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorRole {
    Arrow,
    Hand,
    Text,
    Crosshair,
    Help,
    Busy,
    Working,
    ResizeHorizontal,
    ResizeVertical,
    ResizeDiagonal,
    Move,
    NotAllowed,
    Precision,
    Link,
    DragDrop,
    Alternate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorThemeKind {
    Aero,
    Classic,
    Modern,
    HighContrast,
    Minimal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CursorImage {
    pub width: u16,
    pub height: u16,
    pub hotspot_x: u16,
    pub hotspot_y: u16,
    pub pixels: [u32; CURSOR_PIXEL_COUNT],
}

impl CursorImage {
    pub const fn empty() -> Self {
        Self {
            width: 0,
            height: 0,
            hotspot_x: 0,
            hotspot_y: 0,
            pixels: [0; CURSOR_PIXEL_COUNT],
        }
    }

    pub fn render_at<T: crate::graphics::surface::RasterTarget>(
        &self,
        target: &mut T,
        x: i32,
        y: i32,
    ) -> Result<(), crate::graphics::GraphicsError> {
        if self.width == 0 || self.height == 0 {
            return Ok(());
        }
        for row in 0..self.height as usize {
            for column in 0..self.width as usize {
                let pixel = self.pixels[row * CURSOR_MAX_SIZE + column];
                let alpha = (pixel >> 24) as u8;
                if alpha == 0 {
                    continue;
                }
                let px = x + column as i32 - self.hotspot_x as i32;
                let py = y + row as i32 - self.hotspot_y as i32;
                if px < 0 || py < 0 || px >= target.width() as i32 || py >= target.height() as i32 {
                    continue;
                }
                let red = (pixel >> 16) as u8;
                let green = (pixel >> 8) as u8;
                let blue = pixel as u8;
                let px = px as usize;
                let py = py as usize;
                let current = target.read_pixel(px, py)?;
                let inverse = 255u16.saturating_sub(alpha as u16);
                let blended = crate::graphics::color::Color::rgba(
                    ((current.red as u16 * inverse + red as u16 * alpha as u16) / 255) as u8,
                    ((current.green as u16 * inverse + green as u16 * alpha as u16) / 255) as u8,
                    ((current.blue as u16 * inverse + blue as u16 * alpha as u16) / 255) as u8,
                    255,
                );
                target.write_pixel(px, py, blended)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CurEntry {
    pub width: u16,
    pub height: u16,
    pub hotspot_x: u16,
    pub hotspot_y: u16,
    pub bytes_in_resource: u32,
    pub offset: u32,
    pub bit_count: u16,
}

pub fn parse_cur(bytes: &[u8]) -> Result<([Option<CurEntry>; 16], usize), CursorError> {
    if bytes.len() < 6 {
        return Err(CursorError::TooShort);
    }
    if read_u16(bytes, 0) != Some(0) || read_u16(bytes, 2) != Some(2) {
        return Err(CursorError::InvalidSignature);
    }
    let count = read_u16(bytes, 4).ok_or(CursorError::InvalidCount)? as usize;
    if !(1..=16).contains(&count) || bytes.len() < 6 + count * 16 {
        return Err(CursorError::InvalidCount);
    }
    let mut entries = [None; 16];
    for index in 0..count {
        let offset = 6 + index * 16;
        let width_byte = bytes[offset];
        let height_byte = bytes[offset + 1];
        let width = if width_byte == 0 {
            256
        } else {
            width_byte as u16
        };
        let height = if height_byte == 0 {
            256
        } else {
            height_byte as u16
        };
        if !(16..=64).contains(&width) || !(16..=64).contains(&height) {
            return Err(CursorError::InvalidDimensions);
        }
        let bytes_in_resource = read_u32(bytes, offset + 8).ok_or(CursorError::InvalidEntry)?;
        let image_offset = read_u32(bytes, offset + 12).ok_or(CursorError::InvalidEntry)?;
        let image_offset = image_offset as usize;
        if image_offset >= bytes.len()
            || image_offset
                .checked_add(bytes_in_resource as usize)
                .is_none_or(|end| end > bytes.len())
        {
            return Err(CursorError::InvalidOffset);
        }
        let hotspot_x = read_u16(bytes, offset + 4).ok_or(CursorError::InvalidHotspot)?;
        let hotspot_y = read_u16(bytes, offset + 6).ok_or(CursorError::InvalidHotspot)?;
        if hotspot_x >= width || hotspot_y >= height {
            return Err(CursorError::InvalidHotspot);
        }
        let bit_count = if image_offset + 40 <= bytes.len() {
            read_u16(bytes, image_offset + 14).unwrap_or(0)
        } else {
            0
        };
        entries[index] = Some(CurEntry {
            width,
            height,
            hotspot_x,
            hotspot_y,
            bytes_in_resource,
            offset: image_offset as u32,
            bit_count,
        });
    }
    Ok((entries, count))
}

pub fn decode_cur(bytes: &[u8]) -> Result<CursorImage, CursorError> {
    let (entries, count) = parse_cur(bytes)?;
    let mut selected = None;
    for entry in entries[..count].iter().flatten() {
        if selected.is_none_or(|selected: CurEntry| entry.width > selected.width) {
            selected = Some(*entry);
        }
    }
    let entry = selected.ok_or(CursorError::InvalidEntry)?;
    if entry.width > CURSOR_MAX_SIZE as u16 || entry.height > CURSOR_MAX_SIZE as u16 {
        return Err(CursorError::InvalidDimensions);
    }
    let mut image = CursorImage::empty();
    image.width = entry.width;
    image.height = entry.height;
    image.hotspot_x = entry.hotspot_x;
    image.hotspot_y = entry.hotspot_y;
    let start = entry.offset as usize;
    if start + 40 > bytes.len() {
        return Err(CursorError::TooShort);
    }
    let header_size = read_u32(bytes, start).ok_or(CursorError::InvalidEntry)? as usize;
    if header_size < 40 {
        return Err(CursorError::InvalidEntry);
    }
    let dib_width = read_u32(bytes, start + 4).ok_or(CursorError::InvalidEntry)? as i32;
    let dib_height = read_u32(bytes, start + 8).ok_or(CursorError::InvalidEntry)? as i32;
    if dib_width <= 0 || dib_height <= 0 {
        return Err(CursorError::InvalidDimensions);
    }
    let bit_count = read_u16(bytes, start + 14).ok_or(CursorError::UnsupportedDib)?;
    let xor_height = if dib_height >= entry.height as i32 * 2 {
        dib_height / 2
    } else {
        dib_height
    };
    if xor_height <= 0 || xor_height > CURSOR_MAX_SIZE as i32 {
        return Err(CursorError::InvalidDimensions);
    }
    let colors_offset = start + header_size;
    let pixel_offset = match bit_count {
        32 => start + header_size,
        24 => start + header_size,
        8 => start + header_size + 1024,
        1 => start + header_size + 8,
        _ => return Err(CursorError::UnsupportedDib),
    };
    let bpp = match bit_count {
        32 => 4,
        24 => 3,
        8 => 1,
        1 => 1,
        _ => return Err(CursorError::UnsupportedDib),
    };
    let row_pitch = align4(entry.width as usize * bpp);
    for row in 0..xor_height as usize {
        let source_y = xor_height as usize - 1 - row;
        for column in 0..entry.width as usize {
            let source_index = pixel_offset + source_y * row_pitch + column * bpp;
            let (red, green, blue, alpha) = match bit_count {
                32 => {
                    if source_index + 4 > bytes.len() {
                        return Err(CursorError::InvalidOffset);
                    }
                    let blue = bytes[source_index];
                    let green = bytes[source_index + 1];
                    let red = bytes[source_index + 2];
                    let alpha = bytes[source_index + 3];
                    (red, green, blue, if alpha == 0 { 255 } else { alpha })
                }
                24 => {
                    if source_index + 3 > bytes.len() {
                        return Err(CursorError::InvalidOffset);
                    }
                    (
                        bytes[source_index + 2],
                        bytes[source_index + 1],
                        bytes[source_index],
                        255,
                    )
                }
                8 => {
                    if source_index + 1 > bytes.len() || colors_offset + 1024 > bytes.len() {
                        return Err(CursorError::InvalidOffset);
                    }
                    let index = bytes[source_index] as usize;
                    let color = colors_offset + index * 4;
                    (bytes[color + 2], bytes[color + 1], bytes[color], 255)
                }
                1 => {
                    if source_index >= bytes.len() {
                        return Err(CursorError::InvalidOffset);
                    }
                    let bit = 7 - (column % 8);
                    let color_index = (bytes[source_index - column % 8 + bit] >> bit) & 1;
                    if color_index == 0 {
                        (0, 0, 0, 255)
                    } else {
                        (255, 255, 255, 255)
                    }
                }
                _ => (0, 0, 0, 0),
            };
            image.pixels[row * CURSOR_MAX_SIZE + column] =
                (alpha as u32) << 24 | (red as u32) << 16 | (green as u32) << 8 | blue as u32;
        }
    }
    Ok(image)
}

pub fn parse_svg(svg: &[u8]) -> Result<SvgCursor, CursorError> {
    if svg.len() > 65536 {
        return Err(CursorError::DocumentTooLarge);
    }
    let document = core::str::from_utf8(svg).map_err(|_| CursorError::InvalidDocument)?;
    if contains_ascii_ignore_case(document, "<script")
        || contains_ascii_ignore_case(document, " onload=")
        || contains_ascii_ignore_case(document, " onclick=")
        || contains_ascii_ignore_case(document, " href=")
        || contains_non_namespace_uri(document)
    {
        return Err(
            if contains_ascii_ignore_case(document, "<script")
                || contains_ascii_ignore_case(document, " on")
            {
                CursorError::ScriptRejected
            } else {
                CursorError::ExternalResource
            },
        );
    }
    let mut width = 32usize;
    let mut height = 32usize;
    if let Some(viewbox) = attribute(document, "viewBox") {
        let mut values = viewbox.split_ascii_whitespace();
        let _x = values.next();
        let _y = values.next();
        if let (Some(w), Some(h)) = (values.next(), values.next()) {
            width = w.parse().map_err(|_| CursorError::InvalidSvgSize)?;
            height = h.parse().map_err(|_| CursorError::InvalidSvgSize)?;
        }
    }
    if let Some(w) = attribute(document, "width") {
        width = parse_svg_dimension(w).unwrap_or(width);
    }
    if let Some(h) = attribute(document, "height") {
        height = parse_svg_dimension(h).unwrap_or(height);
    }
    if !(16..=64).contains(&width) || !(16..=64).contains(&height) {
        return Err(CursorError::InvalidSvgSize);
    }
    let mut hotspot_x = 0u16;
    let mut hotspot_y = 0u16;
    if let Some(hotspot) = attribute(document, "nepos-hotspot") {
        let mut parts = hotspot.split(',');
        hotspot_x = parts
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or(CursorError::InvalidHotspot)?;
        hotspot_y = parts
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or(CursorError::InvalidHotspot)?;
    }
    if hotspot_x >= width as u16 || hotspot_y >= height as u16 {
        return Err(CursorError::InvalidHotspot);
    }
    Ok(SvgCursor {
        width: width as u16,
        height: height as u16,
        hotspot_x,
        hotspot_y,
    })
}

fn contains_non_namespace_uri(document: &str) -> bool {
    for (index, window) in document.as_bytes().windows(7).enumerate() {
        if !window.eq_ignore_ascii_case(b"http://") {
            continue;
        }
        let prefix = &document[..index];
        let tail = &document[index..];
        let is_svg_namespace = (prefix.ends_with("xmlns=\"") || prefix.ends_with("xmlns='"))
            && tail.starts_with("http://www.w3.org/2000/svg");
        if !is_svg_namespace {
            return true;
        }
    }
    contains_ascii_ignore_case(document, "https://")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SvgCursor {
    pub width: u16,
    pub height: u16,
    pub hotspot_x: u16,
    pub hotspot_y: u16,
}

fn attribute<'a>(document: &'a str, name: &str) -> Option<&'a str> {
    let mut remaining = document;
    loop {
        let start = remaining.find(name)?;
        let rest = &remaining[start + name.len()..];
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('=')?;
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            remaining = rest;
            continue;
        }
        let value = rest.strip_prefix(quote)?.split_once(quote)?.0;
        return Some(value);
    }
}

fn parse_svg_dimension(value: &str) -> Option<usize> {
    value.trim_end_matches("px").parse().ok()
}

fn contains_ascii_ignore_case(document: &str, needle: &str) -> bool {
    let document = document.as_bytes();
    let needle = needle.as_bytes();
    if needle.len() > document.len() {
        return false;
    }
    document.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CursorManager {
    theme: CursorThemeKind,
    role: CursorRole,
    size_percent: u8,
    visible: bool,
    x: i32,
    y: i32,
}

impl CursorManager {
    pub const fn new() -> Self {
        Self {
            theme: CursorThemeKind::Aero,
            role: CursorRole::Arrow,
            size_percent: 100,
            visible: true,
            x: 0,
            y: 0,
        }
    }

    pub const fn set_theme(&mut self, theme: CursorThemeKind) {
        self.theme = theme;
    }

    pub const fn theme(&self) -> CursorThemeKind {
        self.theme
    }

    pub const fn set_role(&mut self, role: CursorRole) {
        self.role = role;
    }

    pub const fn role(&self) -> CursorRole {
        self.role
    }

    pub fn set_size(&mut self, percent: u8) -> Result<(), CursorError> {
        if !(50..=200).contains(&percent) {
            return Err(CursorError::InvalidDimensions);
        }
        self.size_percent = percent;
        Ok(())
    }

    pub const fn size_percent(&self) -> u8 {
        self.size_percent
    }

    pub const fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub const fn visible(&self) -> bool {
        self.visible
    }

    pub const fn move_to(&mut self, x: i32, y: i32) {
        self.x = x;
        self.y = y;
    }

    pub const fn position(&self) -> (i32, i32) {
        (self.x, self.y)
    }

    pub fn render<T: crate::graphics::surface::RasterTarget>(
        &self,
        target: &mut T,
    ) -> Result<(), crate::graphics::GraphicsError> {
        if !self.visible {
            return Ok(());
        }
        let image = built_in_cursor(self.role);
        image.render_at(target, self.x, self.y)
    }
}

impl Default for CursorManager {
    fn default() -> Self {
        Self::new()
    }
}

fn built_in_cursor(role: CursorRole) -> CursorImage {
    let mut image = CursorImage::empty();
    image.width = 16;
    image.height = 16;
    image.hotspot_x = 0;
    image.hotspot_y = 0;
    match role {
        CursorRole::Arrow => {
            for y in 0..12usize {
                let width = y + 1;
                for x in 0..width.min(12) {
                    image.pixels[y * CURSOR_MAX_SIZE + x] = 0xff_1a1a1a;
                }
            }
            image.pixels[0] = 0xff_ffffff;
        }
        CursorRole::Hand => {
            for y in 4..12usize {
                for x in 4..12usize {
                    image.pixels[y * CURSOR_MAX_SIZE + x] = 0xff_ffffff;
                }
            }
            image.hotspot_x = 8;
            image.hotspot_y = 8;
        }
        _ => {
            for y in 2..14usize {
                for x in 2..14usize {
                    if x == y || x + y == 15 {
                        image.pixels[y * CURSOR_MAX_SIZE + x] = 0xff_ffffff;
                    }
                }
            }
        }
    }
    image
}

fn align4(value: usize) -> usize {
    (value + 3) & !3
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cur_header_hotspot_and_rejects_malformed_offsets() {
        let mut cur = [0u8; 62];
        cur[0..2].copy_from_slice(&0u16.to_le_bytes());
        cur[2..4].copy_from_slice(&2u16.to_le_bytes());
        cur[4..6].copy_from_slice(&1u16.to_le_bytes());
        cur[6] = 16;
        cur[7] = 16;
        cur[8] = 0;
        cur[9] = 0;
        cur[10..12].copy_from_slice(&1u16.to_le_bytes());
        cur[12..14].copy_from_slice(&1u16.to_le_bytes());
        cur[14..18].copy_from_slice(&40u32.to_le_bytes());
        cur[18..22].copy_from_slice(&22u32.to_le_bytes());
        cur[22..26].copy_from_slice(&40u32.to_le_bytes());
        cur[26..30].copy_from_slice(&16u32.to_le_bytes());
        cur[30..34].copy_from_slice(&32u32.to_le_bytes());
        cur[34..38].copy_from_slice(&1u32.to_le_bytes());
        cur[38..42].copy_from_slice(&0u32.to_le_bytes());
        cur[54..56].copy_from_slice(&32u16.to_le_bytes());
        let (entries, count) = parse_cur(&cur).unwrap();
        assert_eq!(count, 1);
        assert_eq!(entries[0].unwrap().hotspot_x, 1);
        assert_eq!(entries[0].unwrap().hotspot_y, 1);
        cur[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(parse_cur(&cur), Err(CursorError::InvalidOffset));
    }

    #[test]
    fn rejects_external_or_script_svg_and_accepts_safe_shape() {
        assert_eq!(
            parse_svg(b"<svg><script>alert(1)</script></svg>"),
            Err(CursorError::ScriptRejected)
        );
        assert_eq!(
            parse_svg(b"<svg><image href=\"https://example.com/a.png\"/></svg>"),
            Err(CursorError::ExternalResource)
        );
        let parsed = parse_svg(
            b"<svg width=\"32\" height=\"32\" nepos-hotspot=\"1,1\"><rect width=\"32\" height=\"32\" fill=\"#fff\"/></svg>",
        )
        .unwrap();
        assert_eq!(parsed.width, 32);
        assert_eq!(parsed.hotspot_x, 1);
    }

    #[test]
    fn aero_cursor_assets_have_valid_dimensions_and_hotspots() {
        let assets = [
            include_bytes!("../assets/cursors/nepos-normal-select.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-link-select.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-text-select.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-busy.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-working-background.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-precision-select.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-move.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-help-select.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-unavailable.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-vertical-resize.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-horizontal-resize.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-diagonal-resize-1.svg").as_slice(),
            include_bytes!("../assets/cursors/nepos-diagonal-resize-2.svg").as_slice(),
        ];
        assert_eq!(assets.len(), 13);
        for asset in assets {
            let parsed = parse_svg(asset).unwrap();
            assert_eq!((parsed.width, parsed.height), (48, 48));
            assert!(parsed.hotspot_x < parsed.width);
            assert!(parsed.hotspot_y < parsed.height);
        }
        assert_eq!(
            parse_svg(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><image href=\"http://evil.test\"/></svg>"),
            Err(CursorError::ExternalResource)
        );
        assert_eq!(
            parse_svg(b"<svg xmlns=\"HTTP://evil.test/icon.svg\"/>"),
            Err(CursorError::ExternalResource)
        );
    }

    #[test]
    fn cursor_manager_tracks_visibility_theme_role_and_size() {
        let mut manager = CursorManager::new();
        manager.set_theme(CursorThemeKind::HighContrast);
        manager.set_role(CursorRole::Hand);
        manager.move_to(100, 200);
        manager.set_size(150).unwrap();
        assert_eq!(manager.theme(), CursorThemeKind::HighContrast);
        assert_eq!(manager.role(), CursorRole::Hand);
        assert_eq!(manager.position(), (100, 200));
        assert_eq!(manager.size_percent(), 150);
        assert_eq!(manager.set_size(220), Err(CursorError::InvalidDimensions));
    }
}
