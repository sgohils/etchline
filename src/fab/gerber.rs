use super::{Frame, mm};
use crate::model::Point;
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub struct Stroke {
    pub a: Point,
    pub b: Point,
    pub width: i32,
}

pub fn write(frame: Frame, function: &str, polarity: &str, strokes: &[Stroke]) -> String {
    let mut output = format!(
        "%FSLAX43Y43*%\n%MOMM*%\n%TF.FileFunction,{function}*%\n%TF.FilePolarity,{polarity}*%\n%LPD*%\nG01*\n"
    );
    let mut apertures: BTreeMap<_, _> = strokes.iter().map(|stroke| (stroke.width, 0)).collect();
    for (index, (width, aperture)) in apertures.iter_mut().enumerate() {
        *aperture = index + 10;
        writeln!(output, "%ADD{aperture}C,{}*%", mm(i64::from(*width))).unwrap();
    }
    let mut active = None;
    for stroke in strokes {
        let aperture = apertures[&stroke.width];
        if active != Some(aperture) {
            writeln!(output, "D{aperture}*").unwrap();
            active = Some(aperture);
        }
        let [x, y] = frame.point(stroke.a);
        if stroke.a == stroke.b {
            writeln!(output, "X{x}Y{y}D03*").unwrap();
        } else {
            let [end_x, end_y] = frame.point(stroke.b);
            writeln!(output, "X{x}Y{y}D02*\nX{end_x}Y{end_y}D01*").unwrap();
        }
    }
    output.push_str("M02*\n");
    output
}
