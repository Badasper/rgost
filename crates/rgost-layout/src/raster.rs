//! Список отображения → PNG (tiny-skia): для `render_page` и сверки с Typst.

use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder};
use tiny_skia::{Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::fonts::face;
use crate::frame::{Item, Page};

/// Переводит контур глифа из единиц шрифта в пиксели страницы.
struct Sink {
    path: PathBuilder,
    /// Начало глифа на странице, пт.
    origin: (f32, f32),
    /// Пт на единицу шрифта.
    scale: f32,
    /// Пикселей на пт.
    px: f32,
    /// Текст повёрнут на 90° против часовой.
    rotated: bool,
}

impl Sink {
    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        let (dx, dy) = (x * self.scale, y * self.scale);
        // Вдоль базовой линии — вправо или вверх; «вверх» глифа — вверх или влево.
        let (px, py) = if self.rotated {
            (self.origin.0 - dy, self.origin.1 - dx)
        } else {
            (self.origin.0 + dx, self.origin.1 - dy)
        };
        (px * self.px, py * self.px)
    }
}

impl OutlineBuilder for Sink {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.path.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x1, y1) = self.map(x1, y1);
        let (x, y) = self.map(x, y);
        self.path.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.map(x1, y1);
        let (x2, y2) = self.map(x2, y2);
        let (x, y) = self.map(x, y);
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// Рисует страницу в PNG; `ppi` — пикселей на дюйм.
pub fn render(page: &Page, ppi: f32) -> Result<Vec<u8>, String> {
    let pixmap = draw(page, ppi)?;
    let (width, height) = (pixmap.width(), pixmap.height());
    encode_png(width, height, &pixmap.take_demultiplied())
}

/// PNG страницы: то же быстрое сжатие, что и у Typst-движка (см.
/// `rgost_render::encode_png`): страницы рисуются на каждую правку в редакторе.
fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::Filter::Sub);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Рисует страницу в пиксели.
pub fn draw(page: &Page, ppi: f32) -> Result<Pixmap, String> {
    let px = ppi / 72.0;
    let mut pixmap = Pixmap::new(
        (page.width * px).ceil() as u32,
        (page.height * px).ceil() as u32,
    )
    .ok_or("пустая страница")?;
    pixmap.fill(tiny_skia::Color::WHITE);

    for item in &page.items {
        match item {
            Item::Text {
                x,
                baseline,
                run,
                color,
                rotated,
            } => {
                let font = face(run.style);
                let mut paint = Paint::default();
                paint.set_color(rgb(*color));
                paint.anti_alias = true;
                let mut pen = *x;
                for g in &run.glyphs {
                    let origin = if *rotated {
                        (*x, *baseline - (pen - *x))
                    } else {
                        (pen, *baseline)
                    };
                    let mut sink = Sink {
                        path: PathBuilder::new(),
                        origin,
                        scale: run.size / font.upem,
                        px,
                        rotated: *rotated,
                    };
                    if font.face.outline_glyph(GlyphId(g.id), &mut sink).is_some() {
                        if let Some(path) = sink.path.finish() {
                            pixmap.fill_path(
                                &path,
                                &paint,
                                tiny_skia::FillRule::Winding,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                    pen += g.advance;
                }
            }
            Item::Line { from, to, width } => {
                let mut pb = PathBuilder::new();
                pb.move_to(from.0 * px, from.1 * px);
                pb.line_to(to.0 * px, to.1 * px);
                stroke(&mut pixmap, pb.finish(), *width * px);
            }
            Item::Rect {
                origin,
                size,
                width,
            } => {
                if let Some(rect) = tiny_skia::Rect::from_xywh(
                    origin.0 * px,
                    origin.1 * px,
                    size.0 * px,
                    size.1 * px,
                ) {
                    stroke(&mut pixmap, Some(PathBuilder::from_rect(rect)), *width * px);
                }
            }
        }
    }
    Ok(pixmap)
}

fn stroke(pixmap: &mut Pixmap, path: Option<tiny_skia::Path>, width: f32) {
    let Some(path) = path else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(tiny_skia::Color::BLACK);
    paint.anti_alias = true;
    let stroke = Stroke {
        width: width.max(1.0),
        ..Default::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn rgb(c: crate::frame::Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba(c.0, c.1, c.2, 1.0).unwrap_or(tiny_skia::Color::BLACK)
}
