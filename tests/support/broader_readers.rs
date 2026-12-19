use etchline::model::{Board, Point};
use gerber_parser::gerber_types::{
    Command, Coordinates, DCode, FunctionCode, GCode, Operation, Unit,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufReader, Cursor, Read};

pub fn zip(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut file = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            (file.name().to_owned(), bytes)
        })
        .collect()
}

pub fn xy(native: [f64; 2]) -> Point {
    native.map(|v| (v * 1000.0).round() as i32)
}

pub fn gerber(bytes: &[u8], board: &Board) -> (BTreeSet<[Point; 2]>, Vec<Vec<Point>>) {
    let result = gerber_parser::parse(BufReader::new(bytes)).unwrap();
    assert!(result.errors().is_empty(), "{:?}", result.errors());
    assert_eq!(result.units, Some(Unit::Millimeters));
    let bounds = board.outline.unwrap();
    let position = |p: &Coordinates| {
        let [x, y] = xy([f64::from(p.x.unwrap()), f64::from(p.y.unwrap())]);
        [bounds.min[0] + x, bounds.max[1] - y]
    };
    let mut strokes = BTreeSet::new();
    let mut regions = Vec::new();
    let mut region = None;
    let mut previous = None;
    for command in result.commands() {
        match command {
            Command::FunctionCode(FunctionCode::GCode(GCode::RegionMode(true))) => {
                assert!(region.replace(Vec::new()).is_none());
            }
            Command::FunctionCode(FunctionCode::GCode(GCode::RegionMode(false))) => {
                let mut vertices: Vec<Point> = region.take().unwrap();
                assert_eq!(vertices.pop(), vertices.first().copied());
                regions.push(vertices);
            }
            Command::FunctionCode(FunctionCode::DCode(DCode::Operation(operation))) => {
                match operation {
                    Operation::Move(Some(p)) => {
                        let p = position(p);
                        previous = Some(p);
                        if let Some(vertices) = &mut region {
                            assert!(vertices.is_empty());
                            vertices.push(p);
                        }
                    }
                    Operation::Interpolate(Some(p), None) => {
                        let p = position(p);
                        if let Some(vertices) = &mut region {
                            vertices.push(p);
                        } else {
                            let a = previous.unwrap();
                            strokes.insert([a.min(p), a.max(p)]);
                        }
                        previous = Some(p);
                    }
                    Operation::Flash(Some(_)) => {}
                    other => panic!("unexpected command {other:?}"),
                }
            }
            _ => {}
        }
    }
    assert!(region.is_none());
    (strokes, regions)
}

pub fn slots(bytes: &[u8], board: &Board, plated: bool) -> BTreeMap<[Point; 2], i32> {
    let text = std::str::from_utf8(bytes).unwrap();
    let bounds = board.outline.unwrap();
    let (function, tool_type) = if plated {
        ("Plated,1,2,PTH", ";TYPE=PLATED")
    } else {
        ("NonPlated,1,2,NPTH", ";TYPE=NON_PLATED")
    };
    assert!(text.starts_with(&format!("M48\n; #@! TF.FileFunction,{function}\nMETRIC\n")));
    assert!(text.ends_with("M30\n"));
    let (header, body) = text.split_once("%\nG05\n").unwrap();
    let mut tools = BTreeMap::new();
    let mut has_tool_type = false;
    for line in header.lines() {
        if let Some((tool, size)) = line.strip_prefix('T').and_then(|s| s.split_once('C')) {
            assert!(has_tool_type);
            tools.insert(tool, xy([size.parse().unwrap(), 0.0])[0]);
            has_tool_type = false;
        } else {
            has_tool_type = line == tool_type;
        }
    }
    let position = |s: &str| {
        let (x, y) = s.strip_prefix('X').unwrap().split_once('Y').unwrap();
        let [x, y] = xy([x.parse().unwrap(), y.parse().unwrap()]);
        [bounds.min[0] + x, bounds.max[1] - y]
    };
    let mut active = None;
    let mut slots = BTreeMap::new();
    let mut lines = body.lines();
    while let Some(line) = lines.next() {
        if let Some(tool) = line.strip_prefix('T') {
            active = Some(tools[tool]);
        } else if let Some((a, b)) = line.split_once("G85") {
            let [a, b] = [position(a), position(b)];
            assert_ne!(a, b);
            assert!(
                slots
                    .insert([a.min(b), a.max(b)], active.unwrap())
                    .is_none()
            );
            assert_eq!(lines.next(), Some("G05"));
        } else if line.starts_with('X') {
            position(line);
        } else {
            assert_eq!(line, "M30");
        }
    }
    slots
}

pub fn svg_points(path: &str) -> Vec<Vec<Point>> {
    let mut tokens = path.split_whitespace();
    let mut contours = Vec::new();
    while let Some(token) = tokens.next() {
        match token {
            "M" => contours.push(Vec::new()),
            "L" => {}
            "Z" => continue,
            _ => panic!("expected an explicit polygon command, got {token}"),
        }
        let p = xy([0; 2].map(|_| tokens.next().unwrap().parse().unwrap()));
        contours.last_mut().unwrap().push(p);
    }
    contours
}

pub fn contains(contour: &[Point], [x, y]: Point) -> bool {
    contour
        .iter()
        .zip(contour.iter().cycle().skip(1))
        .fold(false, |inside, (&a, &b)| {
            if (a[1] > y) == (b[1] > y) {
                return inside;
            }
            let hit = f64::from(a[0])
                + f64::from(b[0] - a[0]) * f64::from(y - a[1]) / f64::from(b[1] - a[1]);
            inside ^ (f64::from(x) < hit)
        })
}

pub fn stl_cap(stl: &[u8], [x, y, z]: [f32; 3]) -> bool {
    let count = u32::from_le_bytes(stl[80..84].try_into().unwrap()) as usize;
    assert_eq!(stl.len(), 84 + 50 * count);
    stl[84..].as_chunks::<50>().0.iter().any(|facet| {
        let triangle: [[f32; 3]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let offset = 12 + (i * 3 + j) * 4;
                f32::from_le_bytes(facet[offset..offset + 4].try_into().unwrap())
            })
        });
        if triangle.iter().any(|p| (p[2] - z).abs() > 1e-5) {
            return false;
        }
        let signs = std::array::from_fn::<_, 3, _>(|i| {
            let [a, b] = [triangle[i], triangle[(i + 1) % 3]];
            (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
        });
        signs.iter().all(|v| *v >= -1e-5) || signs.iter().all(|v| *v <= 1e-5)
    })
}
