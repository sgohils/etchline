mod check;
mod font;
mod references;

use crate::model::{Board, ComponentTransform, Point, Result, Side, SilkLine, id, point, size};
pub(crate) use check::issues;
pub(crate) use references::{ReferenceReport, generate};

pub(crate) fn has_reference(board: &Board, reference: &str, side: Side) -> bool {
    board
        .silk_text
        .values()
        .any(|text| references::labels(text, reference, side))
}
use serde::{Deserialize, Serialize};

pub(crate) const MAX_TEXT_BYTES: usize = 64;
pub(crate) const MAX_HEIGHT_MM: i32 = 50;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Text {
    pub text: String,
    pub at: Point,
    pub side: Side,
    pub rotation: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_mdeg: Option<i32>,
    pub height: i32,
    pub width: i32,
    pub align: Align,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct FootprintText {
    pub text: Text,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reference: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextEdit {
    id: String,
    text: String,
    at: [f64; 2],
    side: Side,
    rotation: f64,
    height: f64,
    width: f64,
    #[serde(default)]
    align: Align,
    reference: Option<String>,
}

impl TextEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if board.silk.contains_key(&self.id) {
            return Err(format!("identifier {} belongs to a silk line", self.id).into());
        }
        if !self.text.bytes().all(|b| (b' '..=b'~').contains(&b)) {
            return Err("silk text supports only printable ASCII (spaces through ~)".into());
        }
        if self.text.len() > MAX_TEXT_BYTES || self.text.trim().is_empty() {
            return Err("silk text requires 1 to 64 characters, including a visible glyph".into());
        }
        let rotation_mdeg = crate::pad_geometry::orientation(self.rotation)?;
        let height = size(self.height)?;
        if height > MAX_HEIGHT_MM * 1000 {
            return Err(format!("silk text height exceeds {MAX_HEIGHT_MM} mm").into());
        }
        let reference = self.reference.or_else(|| {
            board
                .silk_text
                .get(&self.id)
                .and_then(|text| text.reference.clone())
        });
        if let Some(reference) = &reference
            && !board.components.contains_key(reference)
        {
            return Err(format!("unknown placed reference {reference}").into());
        }
        board.silk_text.insert(
            self.id,
            Text {
                text: self.text,
                at: point(self.at)?,
                side: self.side,
                rotation: if rotation_mdeg % 90_000 == 0 {
                    (rotation_mdeg / 1000) as i16
                } else {
                    0
                },
                rotation_mdeg: (rotation_mdeg % 90_000 != 0).then_some(rotation_mdeg),
                height,
                width: size(self.width)?,
                align: self.align,
                reference,
                automatic: false,
            },
        );
        Ok(())
    }
}

pub(crate) fn put_line(
    board: &mut Board,
    name: String,
    line: SilkLine,
    replace: bool,
) -> Result<()> {
    if replace {
        let existing = board
            .silk
            .get_mut(&name)
            .ok_or_else(|| format!("unknown silk line {name}"))?;
        *existing = line;
    } else {
        id(&name)?;
        if board.silk.contains_key(&name) || board.silk_text.contains_key(&name) {
            return Err(format!("duplicate identifier {name}").into());
        }
        board.silk.insert(name, line);
    }
    Ok(())
}

pub(crate) fn delete(board: &mut Board, name: &str) -> Result<()> {
    if board.silk_text.remove(name).is_none() && board.silk.remove(name).is_none() {
        return Err(format!("unknown silk marking {name}").into());
    }
    Ok(())
}

impl Text {
    pub fn strokes(&self) -> Vec<SilkLine> {
        let scale = |unit| (unit * self.height + 3) / 7;
        let extent = scale((self.text.len() as i32).saturating_sub(1) * 6 + 4);
        let anchor = match self.align {
            Align::Left => 0,
            Align::Center => extent / 2,
            Align::Right => extent,
        };
        let mut strokes = Vec::new();
        let transform = ComponentTransform::from_mdeg(
            self.at,
            self.rotation_mdeg
                .unwrap_or(i32::from(self.rotation) * 1000),
            self.side,
        );
        for (i, byte) in self.text.bytes().enumerate() {
            // Project files written by older or external tools may bypass edit validation.
            if !(b' '..=b'~').contains(&byte) {
                continue;
            }
            let position =
                |[x, y]: Point| transform.point([scale(i as i32 * 6 + x) - anchor, scale(y)]);
            for mut path in font::paths(byte) {
                let Some(start) = path.next() else { continue };
                let mut a = position(start);
                for end in path {
                    let b = position(end);
                    strokes.push(SilkLine {
                        a,
                        b,
                        width: self.width,
                        side: self.side,
                    });
                    a = b;
                }
            }
        }
        strokes
    }
}

pub(crate) use check::extent as stroke_extent;

pub(crate) struct Marking<'a> {
    pub id: &'a str,
    pub lines: Vec<SilkLine>,
}

pub(crate) fn artwork(board: &Board) -> Vec<Marking<'_>> {
    board
        .silk
        .iter()
        .map(|(id, line)| Marking {
            id,
            lines: vec![line.clone()],
        })
        .chain(board.silk_text.iter().map(|(id, text)| Marking {
            id,
            lines: text.strokes(),
        }))
        .collect()
}

pub(crate) fn report(board: &Board, revision: u64, path: &std::path::Path) -> Result<usize> {
    use serde_json::json;
    let artwork = artwork(board);
    let strokes = artwork
        .iter()
        .map(|mark| (mark.id, &mark.lines))
        .collect::<std::collections::BTreeMap<_, _>>();
    let data = json!({"revision":revision,"units":"um","lines":board.silk,
        "text":board.silk_text,"strokes":strokes,"issues":issues(board,&artwork)});
    crate::project::publish_atomic(path, |out| {
        serde_json::to_writer_pretty(out, &data)?;
        Ok(())
    })?;
    Ok(artwork.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};

    #[test]
    fn printable_ascii_uses_deterministic_native_strokes() {
        let native = Text {
            text: "L".into(),
            at: [5000, 6000],
            side: Side::Bottom,
            rotation: 90,
            rotation_mdeg: None,
            height: 700,
            width: 175,
            align: Align::Left,
            reference: None,
            automatic: false,
        };
        let strokes = native.strokes();
        assert_eq!(
            strokes[0],
            SilkLine {
                a: [5000, 6000],
                b: [4300, 6000],
                side: Side::Bottom,
                width: 175
            }
        );
        assert_eq!(strokes[1].b, [4300, 5600]);
        for byte in b'!'..=b'~' {
            assert!(
                !Text {
                    text: char::from(byte).to_string(),
                    ..native.clone()
                }
                .strokes()
                .is_empty(),
                "missing glyph {}",
                char::from(byte)
            );
        }
    }

    #[test]
    fn text_and_lines_can_be_replaced_and_deleted_by_id() {
        let mut board = Board::default();
        for data in [
            r#"{"op":"silk_text","id":"marker","text":"USB","at":[2,2],"side":"top","rotation":0,"height":1,"width":0.15}"#,
            r#"{"op":"silk_text","id":"marker","text":"REV A","at":[4,2],"side":"top","rotation":90,"height":1,"width":0.15}"#,
            r#"{"op":"silk_line","id":"dot","from":[1,2],"to":[1,2],"side":"top","width":0.4}"#,
            r#"{"op":"silk_line","id":"dot","replace":true,"from":[2,2],"to":[2,2],"side":"top","width":0.4}"#,
        ] {
            edit(
                &mut board,
                serde_json::from_str::<Edit>(data).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        assert_eq!(board.silk["dot"].a, [2000, 2000]);
        assert_eq!(board.silk_text["marker"].text, "REV A");
        assert_eq!(board.silk_text["marker"].at, [4000, 2000]);
        let serialized = serde_json::to_vec(&board).unwrap();
        let loaded: Board = serde_json::from_slice(&serialized).unwrap();
        assert_eq!(loaded, board);
        for id in ["marker", "dot"] {
            delete(&mut board, id).unwrap();
        }
        assert!(artwork(&board).is_empty());
    }
}
