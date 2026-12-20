use crate::model::Result;

#[derive(Clone, Debug)]
pub(super) struct Expr {
    node: Node,
    pub(super) start: Option<usize>,
}

#[derive(Clone, Debug)]
enum Node {
    Atom(String),
    List(Vec<Expr>),
}

impl Expr {
    pub fn atom(&self) -> Result<&str> {
        match &self.node {
            Node::Atom(value) => Ok(value),
            Node::List(_) => Err("expected a KiCad atom".into()),
        }
    }

    pub fn list(&self) -> Result<&[Self]> {
        match &self.node {
            Node::List(values) => Ok(values),
            Node::Atom(_) => Err("expected a KiCad list".into()),
        }
    }

    pub fn tag(&self) -> Option<&str> {
        self.list().ok()?.first()?.atom().ok()
    }

    pub fn field(&self, name: &str) -> Option<&[Self]> {
        self.field_node(name)?.list().ok()
    }

    pub fn field_node(&self, name: &str) -> Option<&Self> {
        self.list()
            .ok()?
            .iter()
            .find(|entry| entry.tag() == Some(name))
    }

    pub(super) fn synthetic_atom(value: String) -> Self {
        Self {
            node: Node::Atom(value),
            start: None,
        }
    }

    pub(super) fn synthetic_list(values: Vec<Self>) -> Self {
        Self {
            node: Node::List(values),
            start: None,
        }
    }
}

pub(super) fn parse(input: &str) -> Result<Expr> {
    let trimmed = input.trim_start_matches('\u{feff}');
    let prefix_bytes = input.len() - trimmed.len();
    let mut chars = trimmed.char_indices().peekable();
    let mut stack = vec![(0, Vec::new())];
    while let Some((relative, ch)) = chars.next() {
        let start = prefix_bytes + relative;
        let value = match ch {
            '(' => {
                if stack.len() == 64 {
                    return Err("KiCad expression nesting limit exceeded".into());
                }
                stack.push((start, Vec::new()));
                continue;
            }
            ')' if stack.len() > 1 => {
                let (start, values) = stack.pop().expect("nested list");
                stack.last_mut().expect("parent list").1.push(Expr {
                    node: Node::List(values),
                    start: Some(start),
                });
                continue;
            }
            ')' => return Err("unexpected closing KiCad parenthesis".into()),
            '"' => {
                let mut value = String::new();
                loop {
                    match chars.next().ok_or("unterminated KiCad string")?.1 {
                        '"' => break,
                        '\\' => {
                            let escaped = match chars.next().ok_or("unterminated KiCad escape")?.1 {
                                'n' => '\n',
                                'r' => '\r',
                                't' => '\t',
                                other => other,
                            };
                            value.push(escaped);
                        }
                        other => value.push(other),
                    }
                }
                Node::Atom(value)
            }
            other if other.is_whitespace() => continue,
            other => {
                let mut value = String::from(other);
                while let Some((_, next)) =
                    chars.next_if(|(_, c)| !c.is_whitespace() && !['(', ')', '"'].contains(c))
                {
                    value.push(next);
                }
                Node::Atom(value)
            }
        };
        stack.last_mut().expect("root list").1.push(Expr {
            node: value,
            start: Some(start),
        });
    }
    if stack.len() != 1 || stack[0].1.len() != 1 {
        return Err("expected one complete KiCad expression".into());
    }
    Ok(stack[0].1.pop().expect("one expression"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quoted_atoms_and_nested_fields() {
        let root = parse(r#"(footprint "part (rev. 1)" (descr "quoted \"text\""))"#).unwrap();
        assert_eq!(root.tag(), Some("footprint"));
        assert_eq!(root.list().unwrap()[1].atom().unwrap(), "part (rev. 1)");
        assert_eq!(
            root.field("descr").unwrap()[1].atom().unwrap(),
            "quoted \"text\""
        );
        for invalid in ["(", ")", "(a) (b)", "(a \"b)"] {
            assert!(parse(invalid).is_err());
        }
    }
}
