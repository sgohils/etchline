use crate::model::{Board, Result};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    rows: u16,
    columns: u16,
    #[serde(default)]
    gap_mm: [f64; 2],
    maximum_size_mm: Option<[f64; 2]>,
}

impl Input {
    fn copy_count(&self) -> Result<usize> {
        const MAX_COPIES: usize = 100;
        let count = usize::from(self.rows)
            .checked_mul(usize::from(self.columns))
            .ok_or("panel copy count overflows")?;
        if !(1..=32).contains(&self.rows) || !(1..=32).contains(&self.columns) || count > MAX_COPIES
        {
            return Err("panel rows and columns must be 1 to 32 with at most 100 copies".into());
        }
        Ok(count)
    }

    fn layout(&self, board: &Board) -> Result<Layout> {
        let count = self.copy_count()?;
        let outline = board.outline.ok_or("panel source has no board outline")?;
        if let Some(profile) = &board.profile {
            let corners = crate::pour::polygon::corners(outline);
            if profile.has_arcs()
                || !profile.cutouts.is_empty()
                || profile.outer.len() != 4
                || !corners.iter().all(|corner| profile.outer.contains(corner))
            {
                return Err(
                    "panel source must have a rectangular perimeter without routed cutouts".into(),
                );
            }
        }
        let gap = self.gap_mm.map(crate::model::um);
        let [x, y] = gap;
        let gap = [x?, y?];
        if gap.iter().any(|&axis| axis < 0) {
            return Err("panel gaps must be nonnegative".into());
        }
        let extent: [i32; 2] = std::array::from_fn(|axis| outline.max[axis] - outline.min[axis]);
        if extent.iter().any(|&axis| axis <= 0) {
            return Err("panel source outline must have positive dimensions".into());
        }
        let stride: [i64; 2] =
            std::array::from_fn(|axis| i64::from(extent[axis]) + i64::from(gap[axis]));
        let panel_size = [
            stride[0] * i64::from(self.columns) - i64::from(gap[0]),
            stride[1] * i64::from(self.rows) - i64::from(gap[1]),
        ];
        let maximum = self
            .maximum_size_mm
            .map(|[x, y]| {
                Ok::<_, Box<dyn std::error::Error>>([
                    i64::from(crate::model::size(x)?),
                    i64::from(crate::model::size(y)?),
                ])
            })
            .transpose()?
            .unwrap_or([i64::from(crate::model::LIMIT); 2]);
        if (0..2).any(|axis| panel_size[axis] > maximum[axis]) {
            return Err(format!(
                "panel extent {} × {} µm exceeds {} × {} µm",
                panel_size[0], panel_size[1], maximum[0], maximum[1]
            )
            .into());
        }
        let mut instances = Vec::with_capacity(count);
        for row in 0..self.rows {
            for column in 0..self.columns {
                let drawing = [i64::from(column) * stride[0], i64::from(row) * stride[1]];
                instances.push(Instance {
                    id: format!("R{:02}C{:02}", row + 1, column + 1),
                    row,
                    column,
                    offset_um: drawing,
                    native_translation_um: [
                        drawing[0] - i64::from(outline.min[0]),
                        -drawing[1] - i64::from(outline.max[1]),
                    ],
                });
            }
        }
        Ok(Layout {
            source_um: extent,
            size_um: panel_size,
            instances,
        })
    }

    pub(crate) fn inspect(&self, revision: u64, board: &Board) -> Result<Value> {
        let layout = self.layout(board)?;
        Ok(
            json!({"revision":revision,"rows":self.rows,"columns":self.columns,"copy_count":layout.instances.len(),
            "source_size_um":layout.source_um,"size_um":layout.size_um,"instances":layout.instances}),
        )
    }
}

#[derive(Debug, serde::Serialize)]
struct Instance {
    id: String,
    row: u16,
    column: u16,
    offset_um: [i64; 2],
    native_translation_um: [i64; 2],
}

struct Layout {
    source_um: [i32; 2],
    size_um: [i64; 2],
    instances: Vec<Instance>,
}

impl Input {
    pub(crate) fn publish(
        &self,
        snapshot: super::Snapshot<'_>,
        variant: Option<&str>,
        stencil: bool,
        path: &std::path::Path,
    ) -> Result<Value> {
        let revision = snapshot.revision;
        let layout = self.layout(snapshot.board)?;
        let source = super::Bundle::build_with_options(
            snapshot,
            super::Options {
                variant,
                stencil,
                ..Default::default()
            },
        )?;
        let mut files = std::collections::BTreeMap::new();
        for (name, text) in source.files().iter().filter(|(name, _)| {
            ["copper-", "mask-", "paste-"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
                && name.ends_with(".gbr")
        }) {
            files.insert(name.clone(), repeat_gerber(text, &layout)?);
        }
        let source_manifest: Value = serde_json::from_str(&source.files()["manifest.json"])?;
        let inventory: Vec<_> = files
            .keys()
            .map(String::as_str)
            .chain(["manifest.json"])
            .collect();
        let manifest = json!({"format":1,"source_revision":revision,"board_sha256":source_manifest["board_sha256"],
            "status":source_manifest["status"],"checks":source_manifest["checks"],"panel_size_um":layout.size_um,
            "instances":layout.instances,"source_size_um":layout.source_um,"files":inventory,"variant":variant});
        files.insert(
            "manifest.json".to_owned(),
            serde_json::to_string_pretty(&manifest)? + "\n",
        );
        super::publish_archive(path, &files)?;
        Ok(
            json!({"zip":path,"revision":revision,"copy_count":layout.instances.len(),"status":manifest["status"]}),
        )
    }
}

fn repeat_gerber(text: &str, layout: &Layout) -> Result<String> {
    use std::fmt::Write as _;
    let lines: Vec<_> = text.lines().collect();
    let Some(first) = lines.iter().position(|line| line.starts_with(['D', 'X'])) else {
        return Ok(text.to_owned());
    };
    let mut output = String::new();
    for line in &lines[..first] {
        writeln!(output, "{line}")?;
    }
    for instance in &layout.instances {
        let offset = instance.offset_um.map(|coordinate| coordinate * 1000);
        output.push_str("G01*\n");
        for line in lines[first..].iter().filter(|line| **line != "M02*") {
            if let Some((x, tail)) = line.strip_prefix('X').and_then(|line| line.split_once('Y')) {
                let end = tail
                    .find(|character: char| !character.is_ascii_digit() && character != '-')
                    .unwrap_or(tail.len());
                let x = x.parse::<i64>()? + offset[0];
                let y = tail[..end].parse::<i64>()? + offset[1];
                writeln!(output, "X{x}Y{y}{}", &tail[end..])?;
            } else {
                writeln!(output, "{line}")?;
            }
        }
    }
    output.push_str("M02*\n");
    Ok(output)
}
