use crate::model::Result;

#[derive(Clone, Debug)]
pub(super) enum Expr {
    Atom(String),
    List(Vec<Self>),
}

impl Expr {
    pub fn atom(&self) -> Result<&str> {
        match self {
            Self::Atom(value) => Ok(value),
            Self::List(_) => Err("expected a KiCad atom".into()),
        }
    }

    pub fn list(&self) -> Result<&[Self]> {
        match self {
            Self::List(values) => Ok(values),
            Self::Atom(_) => Err("expected a KiCad list".into()),
        }
    }

    pub fn tag(&self) -> Option<&str> {
        self.list().ok()?.first()?.atom().ok()
    }

    pub fn field(&self, name: &str) -> Option<&[Self]> {
        self.list()
            .ok()?
            .iter()
            .find(|entry| entry.tag() == Some(name))?
            .list()
            .ok()
    }
}

pub(super) fn parse(input: &str) -> Result<Expr> {
    let mut chars = input.trim_start_matches('\u{feff}').chars().peekable();
    let mut stack = vec![Vec::new()];
    while let Some(ch) = chars.next() {
        let value = match ch {
            '(' => {
                if stack.len() == 64 {
                    return Err("KiCad expression nesting limit exceeded".into());
                }
                stack.push(Vec::new());
                continue;
            }
            ')' if stack.len() > 1 => Expr::List(stack.pop().expect("nested list")),
            ')' => return Err("unexpected closing KiCad parenthesis".into()),
            '"' => {
                let mut value = String::new();
                loop {
                    match chars.next().ok_or("unterminated KiCad string")? {
                        '"' => break,
                        '\\' => {
                            let escaped = match chars.next().ok_or("unterminated KiCad escape")? {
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
                Expr::Atom(value)
            }
            other if other.is_whitespace() => continue,
            other => {
                let mut value = String::from(other);
                while let Some(next) =
                    chars.next_if(|c| !c.is_whitespace() && !['(', ')', '"'].contains(c))
                {
                    value.push(next);
                }
                Expr::Atom(value)
            }
        };
        stack.last_mut().expect("root list").push(value);
    }
    if stack.len() != 1 || stack[0].len() != 1 {
        return Err("expected one complete KiCad expression".into());
    }
    Ok(stack[0].pop().expect("one expression"))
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
