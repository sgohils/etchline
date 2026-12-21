use crate::geometry::{self, Copper, point_distance};
use crate::model::{Board, Point, Result, Side};
use crate::project::{Project, publish_atomic};
use crate::visual::preview::{self, Color};
use font8x8::{BASIC_FONTS, UnicodeFonts};
use serde_json::{Value, json};
use std::path::Path;

const MARGIN: u32 = 24;
const KEY: [(&str, Color); 7] = [
    ("Top", preview::TOP),
    ("Bottom", preview::BOTTOM),
    ("Pad", preview::PAD),
    ("Via", preview::VIA),
    ("Drill", preview::DRILL),
    ("Silk", preview::SILK),
    ("Ref", preview::REFERENCE),
];

struct Raster {
    width: u32,
    height: u32,
    scale: f64,
    view: preview::View,
    offset: Point,
    pixels: Vec<u8>,
}

impl Raster {
    fn position(&self, p: Point) -> Point {
        let p = self.view.position(p);
        let origin = self.view.outline.min;
        [
            (f64::from(p[0] - origin[0]) * self.scale).round() as i32 + self.offset[0],
            (f64::from(p[1] - origin[1]) * self.scale).round() as i32 + self.offset[1],
        ]
    }

    fn contains(&self, contour: &[Point], x: i32, y: i32) -> bool {
        let origin = self.view.outline.min;
        let mut point = [
            origin[0] + ((f64::from(x - self.offset[0]) / self.scale).round() as i32),
            origin[1] + ((f64::from(y - self.offset[1]) / self.scale).round() as i32),
        ];
        if self.view.side == Some(Side::Bottom) {
            point[0] = self.view.outline.min[0] + self.view.outline.max[0] - point[0];
        }
        crate::profile::contains(contour, point)
    }

    fn pixel(&mut self, x: i32, y: i32, color: [u8; 3]) {
        if x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32 {
            let offset = (y as usize * self.width as usize + x as usize) * 3;
            self.pixels[offset..offset + 3].copy_from_slice(&color);
        }
    }

    fn shape(&mut self, copper: Copper, color: [u8; 3]) {
        if let Some(contour) = copper.contour() {
            self.region(&[contour], color);
        } else {
            self.paint(copper, color, 0.75);
        }
    }

    fn paint(&mut self, copper: Copper, color: Color, min_radius: f64) {
        let (a, b) = (self.position(copper.a), self.position(copper.b));
        let radius = (copper.radius * self.scale).max(min_radius);
        let bound = (radius + 0.5).ceil() as i32;
        for y in
            (a[1].min(b[1]) - bound).max(0)..=(a[1].max(b[1]) + bound).min(self.height as i32 - 1)
        {
            for x in (a[0].min(b[0]) - bound).max(0)
                ..=(a[0].max(b[0]) + bound).min(self.width as i32 - 1)
            {
                let coverage = radius + 0.5 - point_distance([x, y], a, b);
                if coverage >= 1.0 {
                    self.pixel(x, y, color);
                } else if coverage > 0.0 {
                    let offset = (y as usize * self.width as usize + x as usize) * 3;
                    let mixed = std::array::from_fn(|i| {
                        let old = f64::from(self.pixels[offset + i]);
                        (old + (f64::from(color[i]) - old) * coverage).round() as u8
                    });
                    self.pixel(x, y, mixed);
                }
            }
        }
    }

    fn region(&mut self, contours: &[Vec<Point>], color: Color) {
        let paths: Vec<Vec<_>> = contours
            .iter()
            .map(|path| {
                path.iter()
                    .map(|&p| {
                        let native = self.view.position(p);
                        std::array::from_fn::<_, 2, _>(|i| {
                            f64::from(native[i] - self.view.outline.min[i]) * self.scale
                                + f64::from(self.offset[i])
                        })
                    })
                    .collect()
            })
            .collect();
        let (low, high) = paths[0]
            .iter()
            .map(|p| p[1])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), y| {
                (low.min(y), high.max(y))
            });
        let mut crossings = Vec::new();
        let mut coverage = vec![0.0_f32; self.width as usize];
        for y in ((low - 0.5).floor() as i32).max(0)
            ..((high + 0.5).ceil() as i32).min(self.height as i32)
        {
            coverage.fill(0.0);
            let mut painted = self.width as usize..self.width as usize;
            for offset in [-0.375, -0.125, 0.125, 0.375] {
                let row = f64::from(y) + offset;
                crossings.clear();
                for path in &paths {
                    for (&[ax, ay], &[bx, by]) in path.iter().zip(path.iter().cycle().skip(1)) {
                        if (ay > row) != (by > row) {
                            crossings.push(ax + (row - ay) * (bx - ax) / (by - ay));
                        }
                    }
                }
                crossings.sort_unstable_by(f64::total_cmp);
                for &[left, right] in crossings.as_chunks::<2>().0 {
                    let start = ((left + 0.5).floor() as i32).clamp(0, self.width as i32) as usize;
                    let end = ((right + 0.5).ceil() as i32).clamp(0, self.width as i32) as usize;
                    if painted.is_empty() {
                        painted = start..end;
                    } else {
                        painted.start = painted.start.min(start);
                        painted.end = painted.end.max(end);
                    }
                    for (x, pixel) in coverage.iter_mut().enumerate().take(end).skip(start) {
                        let centre = x as f64;
                        *pixel += (right.min(centre + 0.5) - left.max(centre - 0.5)).clamp(0.0, 1.0)
                            as f32
                            * 0.25;
                    }
                }
            }
            for x in painted {
                let alpha = coverage[x];
                let index = (y as usize * self.width as usize + x) * 3;
                for (old, new) in self.pixels[index..index + 3].iter_mut().zip(color) {
                    *old = (f32::from(*old) + (f32::from(new) - f32::from(*old)) * alpha).round()
                        as u8;
                }
            }
        }
    }

    fn text(&mut self, [x, y]: Point, text: &str, color: Color, zoom: i32) {
        for (i, character) in text.chars().enumerate() {
            let Some(glyph) = BASIC_FONTS.get(character) else {
                continue;
            };
            for (row, bits) in glyph.into_iter().enumerate() {
                for col in 0..8 {
                    if bits & (1 << col) == 0 {
                        continue;
                    }
                    for dy in 0..zoom {
                        for dx in 0..zoom {
                            self.pixel(
                                x + (i as i32 * 8 + col) * zoom + dx,
                                y + row as i32 * zoom + dy,
                                color,
                            );
                        }
                    }
                }
            }
        }
    }

    fn key(&mut self, y: i32) {
        let view = self.view;
        let entries = KEY.into_iter().filter(move |(label, _)| match *label {
            "Top" => view.includes(Side::Top),
            "Bottom" => view.includes(Side::Bottom),
            _ => true,
        });
        let width: i32 = entries
            .clone()
            .map(|(name, _)| 34 + name.len() as i32 * 16)
            .sum();
        let mut x = (self.width as i32 - width) / 2 + 7;
        for (name, color) in entries {
            for dy in 2..13 {
                for dx in 0..12 {
                    self.pixel(
                        x + dx,
                        y + dy,
                        if name == "Drill" && (dy == 2 || dy == 12 || dx == 0 || dx == 11) {
                            preview::NON_PLATED
                        } else {
                            color
                        },
                    );
                }
            }
            self.text([x + 18, y], name, preview::SILK, 2);
            x += 34 + name.len() as i32 * 16;
        }
    }
}

pub fn render(board: &Board, path: &Path) -> Result<()> {
    render_face(board, path, None, None, false)
}

fn render_face(
    board: &Board,
    path: &Path,
    side: Option<Side>,
    inner: Option<usize>,
    ratsnest: bool,
) -> Result<()> {
    let outline = board.outline.ok_or("PNG export requires an outline")?;
    let view = preview::View {
        outline,
        side,
        inner,
    };
    let [dx, dy] = [
        outline.max[0] - outline.min[0],
        outline.max[1] - outline.min[1],
    ];
    let scale = (1040.0 / f64::from(dx.max(dy))).min(0.045);
    let board_width = (f64::from(dx) * scale).ceil() as u32;
    let width = (board_width + 2 * MARGIN + 1).max(700);
    let mut canvas = Raster {
        width,
        height: (f64::from(dy) * scale).ceil() as u32 + 2 * MARGIN + 37,
        scale,
        view,
        offset: [((width - board_width) / 2) as i32, MARGIN as i32],
        pixels: Vec::new(),
    };
    canvas.pixels = preview::SURROUND.repeat((canvas.width * canvas.height) as usize);
    let bounds = |canvas: &Raster, rect: crate::model::Rect| {
        let [ax, y0] = canvas.position(rect.min);
        let [bx, y1] = canvas.position(rect.max);
        [ax.min(bx), y0, ax.max(bx), y1]
    };
    let [x0, y0, x1, y1] = bounds(&canvas, outline);
    let profile_mask = if let Some(profile) = &board.profile {
        let contours: Vec<_> = profile.contours().map(<[Point]>::to_vec).collect();
        canvas.region(&contours, preview::BOARD);
        Some(
            canvas
                .pixels
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&pixel| pixel != preview::SURROUND)
                .collect::<Vec<_>>(),
        )
    } else {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let edge = x - x0 < 2 || x1 - x < 2 || y - y0 < 2 || y1 - y < 2;
                canvas.pixel(x, y, if edge { preview::EDGE } else { preview::BOARD });
            }
        }
        None
    };
    let selected_layer = view.layer_name(&board.inner_copper_layers);
    for keepout in board.keepouts.values() {
        if selected_layer.is_some_and(|layer| !keepout.includes_layer(layer)) {
            continue;
        }
        let [left, top, right, bottom] = bounds(&canvas, keepout.bounds());
        for y in top.max(y0)..=bottom.min(y1) {
            for x in left.max(x0)..=right.min(x1) {
                if (x + y).rem_euclid(10) < 2
                    && match keepout {
                        crate::model::Keepout::Rectangle(_)
                        | crate::model::Keepout::RestrictedRectangle { .. } => true,
                        crate::model::Keepout::Polygon(polygon)
                        | crate::model::Keepout::RestrictedPolygon { polygon, .. } => {
                            canvas.contains(polygon.points(), x, y)
                        }
                    }
                {
                    canvas.pixel(x, y, [149, 100, 101]);
                }
            }
        }
    }
    let items = geometry::items(board);
    let fills = crate::pour::FillSnapshot::evaluate(board, &items);
    for side in [Side::Bottom, Side::Top]
        .into_iter()
        .filter(|&side| view.includes(side))
    {
        if let Some(fill) = fills.on_layer(side) {
            for region in &fill.regions {
                canvas.region(&region.contours_um, preview::pour_color(side));
            }
        }
        for item in items
            .iter()
            .filter(|item| item.copper.layers.face() == Some(side))
        {
            let layer = if side == Side::Top {
                geometry::CopperLayer::Top
            } else {
                geometry::CopperLayer::Bottom
            };
            if let Some(copper) = item.copper_on_layer(layer) {
                canvas.shape(copper.clone(), preview::copper(item, side));
            }
        }
    }
    if let Some(index) = inner {
        if let Some(fill) = fills.on_copper_layer(geometry::CopperLayer::Inner(index)) {
            for region in &fill.regions {
                canvas.region(&region.contours_um, preview::pour_color(Side::Top));
            }
        }
        for (item, copper) in items.iter().filter_map(|item| {
            item.copper_on_layer(geometry::CopperLayer::Inner(index))
                .map(|copper| (item, copper))
        }) {
            canvas.shape(copper.clone(), preview::copper(item, Side::Top));
        }
    }
    for (item, bore) in items.iter().filter_map(|item| {
        item.bore()
            .filter(|hole| view.includes_layers(hole.layers))
            .map(|hole| (item, hole))
    }) {
        if inner.is_none() {
            if item.has_layer_overrides() {
                for (side, layer) in [
                    (Side::Bottom, geometry::CopperLayer::Bottom),
                    (Side::Top, geometry::CopperLayer::Top),
                ] {
                    if view.includes(side)
                        && let Some(copper) = item.copper_on_layer(layer)
                    {
                        canvas.shape(copper.clone(), preview::copper(item, side));
                    }
                }
            } else {
                canvas.shape(item.copper.clone(), preview::copper(item, Side::Top));
            }
        }
        canvas.shape(bore, preview::DRILL);
    }
    for hole in board.holes.values() {
        let bore = geometry::hole_extent(hole);
        canvas.shape(
            Copper {
                land: None,
                radius: bore.radius + 1.0 / scale,
                ..bore
            },
            preview::NON_PLATED,
        );
        canvas.shape(bore, preview::DRILL);
    }
    let artwork = crate::silk::artwork(board);
    let silk = || artwork.iter().flat_map(|mark| &mark.lines);
    for side in [Side::Bottom, Side::Top]
        .into_iter()
        .filter(|&side| view.includes(side))
    {
        for line in silk().filter(|line| line.side == side) {
            canvas.paint(
                Copper {
                    land: None,
                    a: line.a,
                    b: line.b,
                    radius: f64::from(line.width) / 2.0,
                    layers: crate::geometry::LayerSet::on_face(side),
                },
                view.silk_color(side),
                0.0,
            );
        }
    }
    for reference in preview::references(board, view, &items, &artwork) {
        let size = (f64::from(reference.height) * scale / 8.0).round() as i32;
        if size >= 1 {
            canvas.text(
                canvas.position(reference.at),
                reference.text,
                preview::reference_color(reference.side),
                size,
            );
        }
    }
    if ratsnest {
        for net in crate::ratsnest::Ratsnest::new(board).nets().into_values() {
            for link in net.links {
                let span = link.estimated_length_um.div_ceil(750).max(1);
                let interpolate = |step| {
                    std::array::from_fn(|axis| {
                        let start = link.from_um[axis];
                        start
                            + (i64::from(link.to_um[axis] - start) * i64::from(step)
                                / i64::from(span * 3)) as i32
                    })
                };
                for dash in 0..span {
                    canvas.shape(
                        Copper {
                            land: None,
                            a: interpolate(dash * 3),
                            b: interpolate(dash * 3 + 2),
                            radius: 60.0,
                            layers: crate::geometry::LayerSet::All,
                        },
                        [240, 169, 255],
                    );
                }
            }
        }
    }
    if let (Some(profile), Some(mask)) = (&board.profile, profile_mask) {
        for (a, b) in profile.contours().flat_map(crate::profile::edges) {
            canvas.shape(
                Copper {
                    land: None,
                    a,
                    b,
                    radius: 1.5 / scale,
                    layers: crate::geometry::LayerSet::All,
                },
                preview::EDGE,
            );
        }
        for (pixel, inside) in canvas.pixels.as_chunks_mut::<3>().0.iter_mut().zip(mask) {
            if !inside {
                pixel.copy_from_slice(&preview::SURROUND);
            }
        }
    }
    if let Some(index) = inner {
        canvas.text(
            [MARGIN as i32, y1 + 23],
            &board.inner_copper_layers[index],
            preview::SILK,
            2,
        );
    } else {
        canvas.key(y1 + 23);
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
    save_face(project, revision, png, native, None, None, false)
}

pub(crate) fn save_face(
    project: &Project,
    revision: u64,
    png: &Path,
    native: &Path,
    side: Option<Side>,
    inner: Option<usize>,
    ratsnest: bool,
) -> Result<Value> {
    let selected = project.selected(revision)?;
    render_face(selected.board(revision)?, png, side, inner, ratsnest)?;
    publish_atomic(native, |out| {
        serde_json::to_writer(out, &selected)?;
        Ok(())
    })?;
    Ok(
        json!({"revision": revision, "png": crate::native_path::encode(png), "native": crate::native_path::encode(native)}),
    )
}
