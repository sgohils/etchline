use super::indexed;
use crate::model::Result;
use crate::visual::scene::Scene;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use zip::{ZipWriter, write::SimpleFileOptions};

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;
const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"#;

pub(super) fn encode(scene: &Scene) -> Result<Vec<u8>> {
    let model = model_xml(scene)?;
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", RELATIONSHIPS),
        ("3D/3dmodel.model", &model),
    ] {
        archive.start_file(name, SimpleFileOptions::default())?;
        archive.write_all(content.as_bytes())?;
    }
    Ok(archive.finish()?.into_inner())
}

fn model_xml(scene: &Scene) -> Result<String> {
    let mut model = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<model xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\" ",
        "unit=\"millimeter\" xml:lang=\"en-US\">\n<resources><basematerials id=\"1\">\n",
    ));
    for material in &scene.materials {
        let [r, g, b, a] = material.color;
        let [r, g, b] = [r, g, b].map(srgb);
        let a = (a * 255.0).round() as u8;
        writeln!(
            model,
            "<base name=\"{}\" displaycolor=\"#{r:02X}{g:02X}{b:02X}{a:02X}\"/>",
            attribute(&material.name)
        )?;
    }
    model.push_str("</basematerials>\n");
    let mut lift = 0.0f32;
    for (index, mesh) in scene.meshes.iter().enumerate() {
        writeln!(
            model,
            "<object id=\"{}\" name=\"{}\" type=\"model\" pid=\"1\" pindex=\"{}\"><mesh><vertices>",
            index + 2,
            attribute(&mesh.name),
            mesh.material
        )?;
        let (vertices, faces) = indexed(&mesh.triangles)?;
        for [x, y, z] in vertices {
            lift = lift.max(-z);
            writeln!(model, "<vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>")?;
        }
        model.push_str("</vertices><triangles>\n");
        for [a, b, c] in faces {
            writeln!(model, "<triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"/>")?;
        }
        model.push_str("</triangles></mesh></object>\n");
    }
    model.push_str("</resources><build>\n");
    for id in 2..scene.meshes.len() + 2 {
        if lift > 0.0 {
            writeln!(
                model,
                "<item objectid=\"{id}\" transform=\"1 0 0 0 1 0 0 0 1 0 0 {lift}\"/>"
            )?;
        } else {
            writeln!(model, "<item objectid=\"{id}\"/>")?;
        }
    }
    model.push_str("</build></model>\n");
    Ok(model)
}

fn srgb(linear: f32) -> u8 {
    let value = if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (value * 255.0).round() as u8
}

fn attribute(value: &str) -> String {
    let mut escaped = String::new();
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\t' => escaped.push_str("&#9;"),
            '\n' => escaped.push_str("&#10;"),
            '\r' => escaped.push_str("&#13;"),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => escaped.push('\u{fffd}'),
            _ => escaped.push(ch),
        }
    }
    escaped
}
