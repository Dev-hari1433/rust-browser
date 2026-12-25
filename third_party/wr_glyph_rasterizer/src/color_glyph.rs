/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

//! Draws the glyphs of fonts that describe their colors as shapes (the `COLR` table), such
//! as the emoji of Android 13 and later. FreeType draws only those that are bitmaps.

use skrifa::color::{Brush, ColorGlyphCollection, ColorPainter, ColorStop, CompositeMode, Extend};
use skrifa::color::Transform as FontTransform;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlineGlyphCollection, OutlinePen};
use skrifa::raw::types::BoundingBox;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LinearGradient, Mask, Paint, Path, PathBuilder,
    Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, SweepGradient, Transform,
};

/// Larger ones would not fit into a texture.
const MAX_SIDE: f32 = 2048.0;

/// Pixels in premultiplied BGRA, and where they go: `left` is to the right of the origin and
/// `top` above it.
pub struct ColorGlyph {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

/// Draws a glyph with the first palette of its font. `to_pixels` turns the font's units, with
/// y going up, into pixels, with y going down. The result is `None` for glyphs that have no
/// colors, or no pixels.
pub fn draw(
    font: &[u8],
    index: u32,
    glyph: u32,
    variations: &[(u32, f32)],
    to_pixels: impl FnOnce(f32) -> Transform,
    padding: i32,
) -> Option<ColorGlyph> {
    let font = FontRef::from_index(font, index).ok()?;
    let color_glyph = ColorGlyphCollection::new(&font).get(GlyphId::new(glyph))?;
    let units_per_em = font.head().ok()?.units_per_em();
    if units_per_em == 0 {
        return None;
    }
    let to_pixels = to_pixels(f32::from(units_per_em));
    let settings = variations.iter().map(|(tag, value)| (Tag::from_u32(*tag), *value));
    let location = font.axes().location(settings);
    let outlines = Outlines { glyphs: font.outline_glyphs(), location: LocationRef::from(&location) };

    let area = match color_glyph.bounding_box(&location, Size::unscaled()) {
        Some(area) => box_path(&area)?.transform(to_pixels)?.bounds(),
        None => {
            let mut measure = Measure { outlines: &outlines, transforms: vec![to_pixels], area: None };
            color_glyph.paint(&location, &mut measure).ok()?;
            measure.area?
        }
    };
    let left = area.left().floor() as i32 - padding;
    let top = area.top().floor() as i32 - padding;
    let width = area.right().ceil() - area.left().floor();
    let height = area.bottom().ceil() - area.top().floor();
    if !(width >= 1.0 && height >= 1.0 && width <= MAX_SIDE && height <= MAX_SIDE) {
        return None;
    }
    let width = width as u32 + 2 * padding as u32;
    let height = height as u32 + 2 * padding as u32;

    let palettes = font.color_palettes();
    let palette = palettes.get(0);
    let mut painter = Painter {
        outlines: &outlines,
        palette: palette.as_ref().map(|palette| palette.colors()).unwrap_or_default(),
        everything: Rect::from_xywh(0.0, 0.0, width as f32, height as f32)?,
        transforms: vec![to_pixels.post_translate(-left as f32, -top as f32)],
        clips: Vec::new(),
        layers: vec![(Pixmap::new(width, height)?, BlendMode::SourceOver)],
    };
    color_glyph.paint(&location, &mut painter).ok()?;
    let (pixels, _) = painter.layers.into_iter().next()?;
    let mut bytes = pixels.take();
    for pixel in bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(ColorGlyph { left, top: -top, width, height, bytes })
}

struct Outlines<'a> {
    glyphs: OutlineGlyphCollection<'a>,
    location: LocationRef<'a>,
}

impl Outlines<'_> {
    fn path(&self, glyph: GlyphId) -> Option<Path> {
        let mut pen = Pen(PathBuilder::new());
        let settings = DrawSettings::unhinted(Size::unscaled(), self.location);
        self.glyphs.get(glyph)?.draw(settings, &mut pen).ok()?;
        pen.0.finish()
    }
}

struct Pen(PathBuilder);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, cy, x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

fn box_path(area: &BoundingBox<f32>) -> Option<Path> {
    Rect::from_ltrb(area.x_min, area.y_min, area.x_max, area.y_max).map(PathBuilder::from_rect)
}

fn converted(transform: FontTransform) -> Transform {
    let FontTransform { xx, yx, xy, yy, dx, dy } = transform;
    Transform::from_row(xx, yx, xy, yy, dx, dy)
}

/// Finds the area that a glyph covers, for fonts that do not tell.
struct Measure<'a> {
    outlines: &'a Outlines<'a>,
    transforms: Vec<Transform>,
    area: Option<Rect>,
}

impl ColorPainter for Measure<'_> {
    fn push_transform(&mut self, transform: FontTransform) {
        let current = self.transforms.last().copied().unwrap_or_default();
        self.transforms.push(current.pre_concat(converted(transform)));
    }

    fn pop_transform(&mut self) {
        self.transforms.pop();
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        let current = self.transforms.last().copied().unwrap_or_default();
        let shape = self.outlines.path(glyph).and_then(|path| path.transform(current));
        let Some(shape) = shape.map(|path| path.bounds()) else { return };
        self.area = match self.area {
            Some(area) => Rect::from_ltrb(
                area.left().min(shape.left()),
                area.top().min(shape.top()),
                area.right().max(shape.right()),
                area.bottom().max(shape.bottom()),
            ),
            None => Some(shape),
        };
    }

    fn push_clip_box(&mut self, _: BoundingBox<f32>) {}

    fn pop_clip(&mut self) {}

    fn fill(&mut self, _: Brush<'_>) {}

    fn push_layer(&mut self, _: CompositeMode) {}
}

struct Painter<'a> {
    outlines: &'a Outlines<'a>,
    palette: &'a [skrifa::color::Color],
    everything: Rect,
    transforms: Vec<Transform>,
    /// Each one also contains those before it.
    clips: Vec<Mask>,
    layers: Vec<(Pixmap, BlendMode)>,
}

impl Painter<'_> {
    fn transform(&self) -> Transform {
        self.transforms.last().copied().unwrap_or_default()
    }

    fn push_clip(&mut self, path: Option<Path>) {
        let transform = self.transform();
        let (width, height) = (self.everything.width() as u32, self.everything.height() as u32);
        let mask = match self.clips.last() {
            Some(clip) => Some(clip.clone()),
            None => Mask::new(width, height).map(|mut mask| {
                mask.invert();
                mask
            }),
        };
        let Some(mut mask) = mask else { return };
        match path {
            Some(path) => mask.intersect_path(&path, FillRule::Winding, true, transform),
            // Nothing is visible through an empty shape.
            None => mask.clear(),
        }
        self.clips.push(mask);
    }

    fn color(&self, index: u16, alpha: f32) -> Color {
        // The index for the color of the text is not in the palette. Glyphs are kept
        // without regard to that color, so it is black here.
        let (red, green, blue, own_alpha) = match self.palette.get(usize::from(index)) {
            Some(color) => (color.red, color.green, color.blue, color.alpha),
            None => (0, 0, 0, 255),
        };
        let mut color = Color::from_rgba8(red, green, blue, own_alpha);
        color.apply_opacity(alpha.clamp(0.0, 1.0));
        color
    }

    fn stops(&self, stops: &[ColorStop]) -> Vec<GradientStop> {
        stops
            .iter()
            .map(|stop| GradientStop::new(stop.offset, self.color(stop.palette_index, stop.alpha)))
            .collect()
    }

    fn shader(&self, brush: Brush<'_>, transform: Transform) -> Option<Shader<'static>> {
        let point = |x: f32, y: f32| Point::from_xy(x, y);
        match brush {
            Brush::Solid { palette_index, alpha } => {
                Some(Shader::SolidColor(self.color(palette_index, alpha)))
            }
            Brush::LinearGradient { p0, p1, color_stops, extend } => LinearGradient::new(
                point(p0.x, p0.y),
                point(p1.x, p1.y),
                self.stops(color_stops),
                spread(extend),
                transform,
            ),
            Brush::RadialGradient { c0, r0, c1, r1, color_stops, extend } => {
                let (start, end) = (point(c0.x, c0.y), point(c1.x, c1.y));
                let stops = self.stops(color_stops);
                RadialGradient::new(start, r0.max(0.0), end, r1.max(0.0), stops, spread(extend), transform)
            }
            Brush::SweepGradient { c0, start_angle, end_angle, color_stops, extend } => {
                // The angles are for y going down.
                SweepGradient::new(
                    point(c0.x, -c0.y),
                    start_angle,
                    end_angle,
                    self.stops(color_stops),
                    spread(extend),
                    transform.pre_scale(1.0, -1.0),
                )
            }
        }
    }

    fn fill_path(&mut self, path: &Path, transform: Transform, shader: Option<Shader<'static>>) {
        let (Some(shader), Some((pixels, _))) = (shader, self.layers.last_mut()) else { return };
        let paint = Paint { shader, ..Paint::default() };
        pixels.fill_path(path, &paint, FillRule::Winding, transform, self.clips.last());
    }
}

impl ColorPainter for Painter<'_> {
    fn push_transform(&mut self, transform: FontTransform) {
        self.transforms.push(self.transform().pre_concat(converted(transform)));
    }

    fn pop_transform(&mut self) {
        self.transforms.pop();
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        self.push_clip(self.outlines.path(glyph));
    }

    fn push_clip_box(&mut self, area: BoundingBox<f32>) {
        self.push_clip(box_path(&area));
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let everything = PathBuilder::from_rect(self.everything);
        let shader = self.shader(brush, self.transform());
        self.fill_path(&everything, Transform::identity(), shader);
    }

    fn fill_glyph(&mut self, glyph: GlyphId, transform: Option<FontTransform>, brush: Brush<'_>) {
        let Some(path) = self.outlines.path(glyph) else { return };
        let shader = self.shader(brush, transform.map(converted).unwrap_or_default());
        self.fill_path(&path, self.transform(), shader);
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        let (width, height) = (self.everything.width() as u32, self.everything.height() as u32);
        if let Some(pixels) = Pixmap::new(width, height) {
            self.layers.push((pixels, blend_mode(mode)));
        }
    }

    fn pop_layer(&mut self) {
        // The first one is the glyph itself.
        if self.layers.len() < 2 {
            return;
        }
        let Some((layer, blend_mode)) = self.layers.pop() else { return };
        let Some((below, _)) = self.layers.last_mut() else { return };
        let paint = PixmapPaint { blend_mode, ..PixmapPaint::default() };
        below.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), self.clips.last());
    }
}

fn spread(extend: Extend) -> SpreadMode {
    match extend {
        Extend::Repeat => SpreadMode::Repeat,
        Extend::Reflect => SpreadMode::Reflect,
        _ => SpreadMode::Pad,
    }
}

fn blend_mode(mode: CompositeMode) -> BlendMode {
    match mode {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}
