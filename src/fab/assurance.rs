use crate::model::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MANIFEST: &str = "manifest.json";

struct BundleContents {
    entries: BTreeMap<String, Vec<u8>>,
    manifest: Value,
}

impl BundleContents {
    fn read(path: &Path) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(File::open(path)?)?;
        let mut entries = BTreeMap::new();
        for index in 0..zip.len() {
            let file = zip.by_index(index)?;
            let name = file.name().to_owned();
            if file.is_dir() {
                continue;
            }
            let mut bytes = Vec::new();
            file.take(32 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
            if bytes.len() > 32 * 1024 * 1024 {
                return Err(format!("fabrication member {name} exceeds 32 MiB").into());
            }
            entries.insert(name, bytes);
        }
        let manifest = serde_json::from_slice(
            entries
                .get(MANIFEST)
                .ok_or("fabrication bundle is missing manifest.json")?,
        )?;
        if !matches!(manifest, Value::Object(_)) {
            return Err("invalid fabrication manifest".into());
        }
        Ok(Self { entries, manifest })
    }

    fn report(&self) -> Result<Value> {
        let mut layers = Vec::new();
        let mut drills = Vec::new();
        for (name, bytes) in &self.entries {
            if name.ends_with(".gbr") {
                let text = std::str::from_utf8(bytes)?;
                let function = text.lines().find_map(|line| {
                    line.strip_prefix("%TF.FileFunction,")
                        .and_then(|attribute| attribute.strip_suffix("*%"))
                });
                layers.push(json!({"file":name,"function":function}));
            } else if name.ends_with(".drl") {
                let text = std::str::from_utf8(bytes)?;
                let tools:Vec<_>=text.lines().filter_map(|line| {
                    let (tool,diameter)=line.strip_prefix('T')?.split_once('C')?;
                    Some(json!({"tool":tool.parse::<u32>().ok()?,"diameter_mm":diameter.parse::<f64>().ok()?}))
                }).collect();
                drills.push(json!({"file":name,"tools":tools}));
            }
        }
        Ok(
            json!({"source_revision":self.manifest["source_revision"],"status":self.manifest["status"],
            "checks":self.manifest["checks"],"layers":layers,"drills":drills,"members":self.entries.keys().collect::<Vec<_>>() }),
        )
    }
}

pub(crate) fn inspect(path: &Path) -> Result<Value> {
    BundleContents::read(path)?.report()
}
