use quick_xml::{Reader, events::Event};
use std::collections::BTreeMap;
use std::path::Path;

pub struct Svg {
    pub root: BTreeMap<String, String>,
    groups: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
}

impl Svg {
    pub fn open(path: &Path) -> Self {
        let source = std::fs::read_to_string(path).unwrap();
        let mut reader = Reader::from_str(&source);
        let mut groups = BTreeMap::<String, BTreeMap<_, _>>::new();
        let mut root = BTreeMap::new();
        let mut group = String::new();
        loop {
            match reader.read_event().unwrap() {
                Event::Start(tag) | Event::Empty(tag) => {
                    let fields = || {
                        tag.attributes()
                            .map(|attribute| {
                                let attribute = attribute.unwrap();
                                (
                                    std::str::from_utf8(attribute.key.as_ref()).unwrap().into(),
                                    attribute
                                        .decoded_and_normalized_value(
                                            quick_xml::XmlVersion::Implicit1_0,
                                            reader.decoder(),
                                        )
                                        .unwrap()
                                        .into_owned(),
                                )
                            })
                            .collect::<BTreeMap<String, String>>()
                    };
                    match tag.name().as_ref() {
                        b"svg" => root = fields(),
                        b"g" => group = fields().remove("id").unwrap(),
                        b"line" | b"circle" => {
                            let mut attrs = fields();
                            let id = attrs.remove("data-item").unwrap();
                            assert!(
                                groups
                                    .entry(group.clone())
                                    .or_default()
                                    .insert(id, attrs)
                                    .is_none()
                            );
                        }
                        _ => {}
                    }
                }
                Event::End(tag) if tag.name().as_ref() == b"g" => group.clear(),
                Event::Eof => break,
                _ => {}
            }
        }
        Self { root, groups }
    }

    pub fn item(&self, group: &str, id: &str) -> &BTreeMap<String, String> {
        &self.groups[group][id]
    }

    pub fn frame(&self, width: u32, height: u32) {
        assert_eq!(self.root["xmlns"], "http://www.w3.org/2000/svg");
        assert_eq!(self.root["width"], format!("{width}mm"));
        assert_eq!(self.root["height"], format!("{height}mm"));
        assert_eq!(self.root["viewBox"], format!("0 0 {width} {height}"));
    }
}
