use super::Schematic;
use crate::model::Result;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub(super) struct NavigationTarget {
    pub(super) title: String,
    pub(super) template: Option<String>,
    pub(super) parent: Option<String>,
    pub(super) children: Vec<String>,
    pub(super) references: Vec<String>,
}

pub(super) fn instance_targets(
    schematic: &Schematic,
) -> Result<BTreeMap<String, NavigationTarget>> {
    let root = NavigationTarget {
        title: "Root".into(),
        template: None,
        parent: None,
        children: Vec::new(),
        references: Vec::new(),
    };
    let mut targets = BTreeMap::from([("root".to_owned(), root)]);
    for (path, template) in schematic.expand_template_instances()? {
        let path = String::from(path);
        let parent = path
            .rsplit_once('/')
            .expect("qualified instance path")
            .0
            .to_owned();
        targets
            .get_mut(&parent)
            .expect("parents expand before children")
            .children
            .push(path.clone());
        targets.insert(
            path,
            NavigationTarget {
                title: schematic.templates[template].name.clone(),
                template: Some(template.to_owned()),
                parent: Some(parent),
                children: Vec::new(),
                references: Vec::new(),
            },
        );
    }
    for symbol in schematic.expanded_template_symbols()? {
        if let Some(reference) = schematic.template_reference(&symbol.path, &symbol.local_ref) {
            targets
                .get_mut(&symbol.path)
                .expect("expanded symbol has an instance")
                .references
                .push(reference.into());
        }
    }
    Ok(targets)
}
