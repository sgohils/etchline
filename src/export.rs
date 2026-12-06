use crate::geometry::{self, Copper, point_distance};
use crate::model::{Board, Point, Result, Side};
use crate::project::{Project, publish_atomic};
use serde_json::{Value, json};
use std::path::Path;

const MARGIN: u32 = 22;
const BACKGROUND: [u8; 3] = [18, 25, 35];
const HOLE: [u8; 3] = [11, 16, 22];

struct Raster {
    width: u32,
    height: u32,
    scale: f64,
    origin: Point,
    pixels: Vec<u8>,
}

impl Raster {
    fn position(&self, p: Point) -> Point {
        [
            (f64::from(p[0] - self.origin[0]) * self.scale).round() as i32 + MARGIN as i32,
            (f64::from(p[1] - self.origin[1]) * self.scale).round() as i32 + MARGIN as i32,
        ]
    }

    fn pixel(&mut self, x: i32, y: i32, color: [u8; 3]) {
        if x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32 {
            let offset = (y as usize * self.width as usize + x as usize) * 3;
            self.pixels[offset..offset + 3].copy_from_slice(&color);
        }
    }

    fn shape(&mut self, copper: Copper, color: [u8; 3]) {
        let (a, b) = (self.position(copper.a), self.position(copper.b));
        let radius = (copper.radius * self.scale).max(0.75);
        let bound = radius.ceil() as i32;
        for y in
            (a[1].min(b[1]) - bound).max(0)..=(a[1].max(b[1]) + bound).min(self.height as i32 - 1)
        {
            for x in (a[0].min(b[0]) - bound).max(0)
                ..=(a[0].max(b[0]) + bound).min(self.width as i32 - 1)
            {
                if point_distance([x, y], a, b) <= radius {
                    self.pixel(x, y, color);
                }
            }
        }
    }
}

pub fn render(board: &Board, path: &Path) -> Result<()> {
    let outline = board.outline.ok_or("PNG export requires an outline")?;
    let [dx, dy] = [
        outline.max[0] - outline.min[0],
        outline.max[1] - outline.min[1],
    ];
    let scale = (1040.0 / f64::from(dx.max(dy))).min(0.045);
    let mut canvas = Raster {
        width: (f64::from(dx) * scale).ceil() as u32 + 2 * MARGIN + 1,
        height: (f64::from(dy) * scale).ceil() as u32 + 2 * MARGIN + 1,
        scale,
        origin: outline.min,
        pixels: Vec::new(),
    };
    canvas.pixels = BACKGROUND.repeat((canvas.width * canvas.height) as usize);
    let [x0, y0] = canvas.position(outline.min);
    let [x1, y1] = canvas.position(outline.max);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let edge = x - x0 < 2 || x1 - x < 2 || y - y0 < 2 || y1 - y < 2;
            canvas.pixel(x, y, if edge { [104, 158, 139] } else { [29, 64, 60] });
        }
    }
    for rect in board.keepouts.values() {
        let [left, top] = canvas.position(rect.min);
        let [right, bottom] = canvas.position(rect.max);
        for y in top.max(y0)..=bottom.min(y1) {
            for x in left.max(x0)..=right.min(x1) {
                if (x + y).rem_euclid(10) < 2 {
                    canvas.pixel(x, y, [149, 100, 101]);
                }
            }
        }
    }
    let items = geometry::items(board);
    for (side, color) in [(Side::Bottom, [102, 166, 216]), (Side::Top, [239, 171, 89])] {
        for item in items.iter().filter(|item| item.copper.side == Some(side)) {
            canvas.shape(
                item.copper,
                if item.id.starts_with("track/") {
                    color
                } else {
                    [241, 209, 145]
                },
            );
        }
    }
    for item in items.iter().filter(|item| item.drill.is_some()) {
        canvas.shape(item.copper, [240, 218, 160]);
        canvas.shape(
            Copper {
                radius: f64::from(item.drill.unwrap_or_default()) / 2.0,
                ..item.copper
            },
            HOLE,
        );
    }
    publish_atomic(path, |out| {
        let mut encoder = png::Encoder::new(out, canvas.width, canvas.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&canvas.pixels)?;
        writer.finish()?;
        Ok(())
    })
}

pub fn report(board: &Board, revision: u64, path: &Path) -> Result<usize> {
    let issues = geometry::check(board);
    publish_atomic(path, |out| {
        serde_json::to_writer_pretty(out, &json!({"revision": revision, "issues": issues}))?;
        Ok(())
    })?;
    Ok(issues.len())
}

pub fn save(project: &Project, revision: u64, png: &Path, native: &Path) -> Result<Value> {
    let selected = project.selected(revision)?;
    render(selected.board(revision)?, png)?;
    publish_atomic(native, |out| {
        serde_json::to_writer(out, &selected)?;
        Ok(())
    })?;
    Ok(json!({"revision": revision, "png": png, "native": native}))
}
