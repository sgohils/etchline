use std::collections::BTreeMap;

pub(super) struct Schema {
    types: Vec<(&'static str, u16)>,
    names: Vec<&'static str>,
    records: BTreeMap<&'static str, Layout>,
}

struct Layout {
    kind: u32,
    size: usize,
    fields: BTreeMap<&'static str, (usize, usize)>,
    definition: Vec<u16>,
}

impl Schema {
    pub fn new() -> Self {
        let mut schema = Self {
            types: [
                ("char", 1),
                ("short", 2),
                ("int", 4),
                ("float", 4),
                ("void", 0),
            ]
            .into(),
            names: Vec::new(),
            records: BTreeMap::new(),
        };
        use super::layout::RECORDS;
        for &(name, size, fields) in RECORDS {
            let struct_type = schema.register_type(name, size);
            let mut layout = Layout {
                kind: schema.records.len() as u32,
                size: usize::from(size),
                fields: BTreeMap::new(),
                definition: vec![struct_type, fields.len() as u16],
            };
            let mut offset = 0;
            for &(kind, field, count) in fields {
                let pointer = field.starts_with('*');
                let kind_id = if pointer && !schema.types.iter().any(|(name, _)| *name == kind) {
                    schema.register_type(kind, 0)
                } else {
                    schema
                        .types
                        .iter()
                        .position(|(name, _)| *name == kind)
                        .expect("defined embedded type") as u16
                };
                let width = count
                    * if pointer {
                        8
                    } else {
                        usize::from(schema.types[usize::from(kind_id)].1)
                    };
                let field_id = schema
                    .names
                    .iter()
                    .position(|name| *name == field)
                    .unwrap_or_else(|| {
                        schema.names.push(field);
                        schema.names.len() - 1
                    });
                layout.definition.extend([kind_id, field_id as u16]);
                layout.fields.insert(field, (offset, width));
                offset += width;
            }
            assert_eq!(offset, layout.size, "{name}");
            schema.records.insert(name, layout);
        }
        schema
    }

    fn register_type(&mut self, name: &'static str, size: u16) -> u16 {
        if let Some(index) = self
            .types
            .iter()
            .position(|(existing, _)| *existing == name)
        {
            self.types[index].1 = size;
            index as u16
        } else {
            self.types.push((name, size));
            (self.types.len() - 1) as u16
        }
    }

    pub fn record(&self, name: &'static str) -> Record<'_> {
        let layout = &self.records[name];
        Record {
            layout,
            data: vec![0; layout.size],
        }
    }

    pub fn dna(&self) -> Vec<u8> {
        let mut data = Vec::from(*b"SDNA");
        strings(
            &mut data,
            b"NAME",
            self.names.iter().copied(),
            self.names.len(),
        );
        strings(
            &mut data,
            b"TYPE",
            self.types.iter().map(|(name, _)| *name),
            self.types.len(),
        );
        data.extend(b"TLEN");
        data.extend(self.types.iter().flat_map(|(_, size)| size.to_le_bytes()));
        align(&mut data);
        data.extend(b"STRC");
        data.extend((self.records.len() as u32).to_le_bytes());
        let mut records: Vec<_> = self.records.values().collect();
        records.sort_by_key(|layout| layout.kind);
        data.extend(
            records
                .into_iter()
                .flat_map(|layout| layout.definition.iter().flat_map(|part| part.to_le_bytes())),
        );
        data
    }
}

fn strings<'a>(
    data: &mut Vec<u8>,
    tag: &[u8; 4],
    strings: impl Iterator<Item = &'a str>,
    count: usize,
) {
    data.extend(tag);
    data.extend((count as u32).to_le_bytes());
    for string in strings {
        data.extend(string.as_bytes());
        data.push(0);
    }
    align(data);
}

fn align(data: &mut Vec<u8>) {
    data.resize(data.len().next_multiple_of(4), 0);
}

pub(super) struct Record<'a> {
    layout: &'a Layout,
    pub data: Vec<u8>,
}

impl Record<'_> {
    pub fn kind(&self) -> u32 {
        self.layout.kind
    }

    pub fn set(&mut self, field: &str, bytes: impl AsRef<[u8]>) {
        let (offset, width) = self.layout.fields[field];
        let bytes = bytes.as_ref();
        assert!(bytes.len() <= width, "{field}");
        self.data[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
}
