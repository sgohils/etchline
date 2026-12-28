use crate::model::Result;

#[derive(Clone, Debug)]
pub(super) struct Expr {
    node: Node,
    pub(super) start: Option<usize>,
    pub(super) end: Option<usize>,
}

#[derive(Clone, Debug)]
enum Node {
    Atom(String),
    List(Vec<Expr>),
}

#[derive(Default, serde::Serialize)]
pub(crate) struct Quantization {
    coordinates_rounded: usize,
    pub(super) maximum_error_um: f64,
    largest_feature: String,
    largest_source_byte_range: Option<[usize; 2]>,
}

impl Expr {
    pub(super) fn quantize_coordinates(&mut self) -> Option<Quantization> {
        fn visit(node: &mut Expr, parent: &str, summary: &mut Quantization) {
            let Some(tag) = node.tag().map(str::to_owned) else {
                return;
            };
            let feature = format!("{parent}/{tag}");
            let Node::List(values) = &mut node.node else {
                return;
            };
            if matches!(
                tag.as_str(),
                "at" | "start" | "mid" | "end" | "center" | "xy"
            ) {
                for value in values.iter_mut().skip(1).take(2) {
                    let span = value.span().map(|range| [range.start, range.end]);
                    let Node::Atom(text) = &mut value.node else {
                        continue;
                    };
                    let Ok(mm) = text.parse::<f64>() else {
                        continue;
                    };
                    if !mm.is_finite() || mm.abs() > 200.0 {
                        continue;
                    }
                    let um = mm * 1000.0;
                    let nearest = um.round();
                    let error = (um - nearest).abs();
                    if error <= 1e-7 {
                        continue;
                    }
                    *text = format!("{:.3}", nearest / 1000.0);
                    summary.coordinates_rounded += 1;
                    if error > summary.maximum_error_um {
                        summary.maximum_error_um = error;
                        summary.largest_feature = feature.clone();
                        summary.largest_source_byte_range = span;
                    }
                }
            }
            for child in values.iter_mut().skip(1) {
                visit(child, &feature, summary);
            }
        }
        let mut summary = Quantization::default();
        visit(self, "", &mut summary);
        (summary.coordinates_rounded > 0).then_some(summary)
    }

    pub(super) fn span(&self) -> Option<std::ops::Range<usize>> {
        Some(self.start?..self.end?)
    }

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
            end: None,
        }
    }

    pub(super) fn synthetic_list(values: Vec<Self>) -> Self {
        Self {
            node: Node::List(values),
            start: None,
            end: None,
        }
    }
}

#[derive(Debug, serde::Serialize)]
pub(super) struct ParseError {
    message: String,
    pub(super) byte_offset: usize,
    line: usize,
    column: usize,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} at line {}, column {} (byte offset {})",
            self.message, self.line, self.column, self.byte_offset
        )
    }
}

impl std::error::Error for ParseError {}

fn render_error(input: &str, offset: usize, message: &str) -> ParseError {
    let byte_offset = offset.min(input.len());
    let prefix = &input[..input.floor_char_boundary(byte_offset)];
    let line = prefix.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let column = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    ParseError {
        message: message.to_owned(),
        byte_offset,
        line,
        column,
    }
}

const MAX_NESTING: usize = 63;
const MAX_NODES: usize = 2_000_000;

pub(super) fn parse(input: &str) -> Result<Expr> {
    parse_with_limit(input, MAX_NESTING, MAX_NODES)
}

fn parse_with_limit(input: &str, maximum_depth: usize, maximum_nodes: usize) -> Result<Expr> {
    let trimmed = input.trim_start_matches('\u{feff}');
    let prefix_bytes = input.len() - trimmed.len();
    let mut chars = trimmed.char_indices().peekable();
    let mut stack = vec![(0, Vec::new())];
    let mut remaining = maximum_nodes;
    while let Some((relative, ch)) = chars.next() {
        let start = prefix_bytes + relative;
        if ch != ')' && !ch.is_whitespace() {
            remaining = remaining.checked_sub(1).ok_or_else(|| {
                render_error(input, start, "KiCad expression node budget exceeded")
            })?;
        }
        let value = match ch {
            '(' => {
                if stack.len() > maximum_depth {
                    return Err(render_error(
                        input,
                        start,
                        "KiCad expression nesting limit exceeded",
                    )
                    .into());
                }
                stack.push((start, Vec::new()));
                continue;
            }
            ')' if stack.len() > 1 => {
                let (start, values) = stack.pop().expect("nested list");
                stack.last_mut().expect("parent list").1.push(Expr {
                    node: Node::List(values),
                    start: Some(start),
                    end: Some(prefix_bytes + relative + ch.len_utf8()),
                });
                continue;
            }
            ')' => {
                return Err(
                    render_error(input, start, "unexpected closing KiCad parenthesis").into(),
                );
            }
            '"' => {
                let mut value = String::new();
                loop {
                    match chars
                        .next()
                        .ok_or_else(|| {
                            render_error(input, input.len(), "unterminated KiCad string")
                        })?
                        .1
                    {
                        '"' => break,
                        '\\' => {
                            let escaped = match chars
                                .next()
                                .ok_or_else(|| {
                                    render_error(input, input.len(), "unterminated KiCad escape")
                                })?
                                .1
                            {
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
            end: Some(
                chars
                    .peek()
                    .map_or(input.len(), |(next, _)| prefix_bytes + *next),
            ),
        });
    }
    if stack.len() != 1 || stack[0].1.len() != 1 {
        return Err(
            render_error(input, input.len(), "expected one complete KiCad expression").into(),
        );
    }
    Ok(stack[0].1.pop().expect("one expression"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_multibyte_atom_range_is_exact_source_slice() {
        let source = "(footprint \"μ-part\")";
        let root = parse(source).unwrap();
        let atom = &root.list().unwrap()[1];
        let range = atom.start.unwrap()..atom.end.unwrap();
        assert_eq!(&source[range], "\"μ-part\"");
    }

    #[test]
    fn renders_crlf_and_multiline_error_location() {
        let source = "(root\r\n (child\n  ))";
        let offset = source.rfind("))").unwrap() + 1;
        assert_eq!(
            render_error(source, offset, "unexpected token").to_string(),
            format!("unexpected token at line 3, column 4 (byte offset {offset})")
        );
    }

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

#[cfg(test)]
#[test]
fn nesting_limit_is_checked_at_the_offending_open_parenthesis() {
    assert!(parse_with_limit("(a (b))", 2, MAX_NODES).is_ok());
    let error = parse_with_limit("(a\n (b (c)))", 2, MAX_NODES)
        .unwrap_err()
        .to_string();
    assert!(error.contains("nesting limit"));
    assert!(error.contains("line 2, column 5"), "{error}");
}

#[cfg(test)]
#[test]
fn wide_lists_respect_the_decoded_node_budget() {
    assert!(parse_with_limit("(root a b c)", MAX_NESTING, 5).is_ok());
    let error = parse_with_limit("(root a b c d)", MAX_NESTING, 5)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("node budget exceeded at line 1, column 13"),
        "{error}"
    );
}

#[cfg(test)]
#[test]
fn quantization_reports_the_largest_source_coordinate_error() {
    let source = "(kicad_pcb (segment (start 1.000123 2.000420) (end -3.00010 4)))";
    let mut root = parse(source).unwrap();
    let summary = root.quantize_coordinates().unwrap();
    assert_eq!(summary.coordinates_rounded, 3);
    assert!((summary.maximum_error_um - 0.42).abs() < 1e-8);
    assert_eq!(summary.largest_feature, "/kicad_pcb/segment/start");
    let [start, end] = summary.largest_source_byte_range.unwrap();
    assert_eq!(&source[start..end], "2.000420");
}
