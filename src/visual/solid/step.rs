use std::collections::BTreeMap;
use std::fmt::Write;

const HEADER: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('Etchline drilled substrate'),'2;1');\nFILE_NAME('board.step','1970-01-01T00:00:00',('Etchline'),('Etchline'),'Etchline','Etchline','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n";

struct Step {
    text: String,
    next: usize,
}

pub(super) struct Envelope {
    pub name: String,
    pub corners: [[f64; 2]; 4],
    pub low: f64,
    pub high: f64,
}

pub(super) struct FacetedBody {
    pub name: String,
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[usize; 3]>,
}

impl FacetedBody {
    pub(super) fn bounds(&self) -> [[f64; 3]; 2] {
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for point in &self.vertices {
            for axis in 0..3 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
        [low, high]
    }

    pub(super) fn closed(
        name: String,
        mesh: &[crate::visual::mesh::Triangle],
    ) -> Result<Self, &'static str> {
        let mut vertices = Vec::new();
        let mut indices = BTreeMap::new();
        let mut triangles = Vec::new();
        let mut edges = BTreeMap::<(usize, usize), Vec<(usize, bool)>>::new();
        for (index, triangle) in mesh.iter().enumerate() {
            if triangle.iter().flatten().any(|value| !value.is_finite()) {
                return Err("nonfinite model coordinates");
            }
            let indices = triangle.map(|point| {
                let key = point.map(|value| (f64::from(value) * 1_000_000.0).round() as i64);
                *indices.entry(key).or_insert_with(|| {
                    vertices.push(key.map(|value| value as f64 / 1_000_000.0));
                    vertices.len() - 1
                })
            });
            if indices[0] == indices[1] || indices[1] == indices[2] || indices[2] == indices[0] {
                return Err("coincident vertices after STEP rounding");
            }
            let [a, b, c] = indices.map(|index| vertices[index]);
            let normal = cross(subtract(b, a), subtract(c, a));
            if dot(normal, normal) <= 1e-24 {
                return Err("degenerate model triangle");
            }
            for (a, b) in triangle_edges(indices) {
                edges
                    .entry(edge_key(a, b))
                    .or_default()
                    .push((index, a < b));
            }
            triangles.push(indices);
        }
        if triangles.len() < 4 {
            return Err("a closed model shell requires at least four triangles");
        }
        let mut adjacent = vec![Vec::new(); triangles.len()];
        for uses in edges.values() {
            let [(a, first), (b, second)] = uses.as_slice() else {
                return Err("each shell edge must belong to exactly two faces");
            };
            if first == second {
                return Err("adjacent shell faces have inconsistent winding");
            }
            adjacent[*a].push(*b);
            adjacent[*b].push(*a);
        }
        let mut seen = vec![false; triangles.len()];
        let mut pending = vec![0];
        while let Some(index) = pending.pop() {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            pending.extend(
                adjacent[index]
                    .iter()
                    .copied()
                    .filter(|&neighbor| !seen[neighbor]),
            );
        }
        if seen.contains(&false) {
            return Err("model contains disconnected shells");
        }
        let origin = vertices[0];
        let volume: f64 = triangles
            .iter()
            .map(|indices| {
                let [a, b, c] = indices.map(|index| subtract(vertices[index], origin));
                dot(a, cross(b, c))
            })
            .sum();
        if !volume.is_finite() || volume.abs() < 1e-12 {
            return Err("model shell has zero volume");
        }
        if volume < 0.0 {
            triangles.iter_mut().for_each(|face| face.swap(1, 2));
        }
        Ok(Self {
            name,
            vertices,
            triangles,
        })
    }
}

fn triangle_edges([a, b, c]: [usize; 3]) -> [(usize, usize); 3] {
    [(a, b), (b, c), (c, a)]
}

fn edge_key(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn direction(v: [f64; 3]) -> [f64; 3] {
    let length = dot(v, v).sqrt();
    v.map(|value| value / length)
}

impl Step {
    fn entity(&mut self, value: impl std::fmt::Display) -> usize {
        let id = self.next;
        self.next += 1;
        writeln!(self.text, "#{id}={value};").expect("writing to String");
        id
    }

    fn point(&mut self, point: [f64; 3]) -> usize {
        self.entity(format_args!("CARTESIAN_POINT('',{})", xyz(point)))
    }

    fn direction(&mut self, direction: [f64; 3]) -> usize {
        self.entity(format_args!("DIRECTION('',{})", xyz(direction)))
    }

    fn axis(&mut self, at: [f64; 3], normal: [f64; 3], x: [f64; 3]) -> usize {
        let at = self.point(at);
        let normal = self.direction(normal);
        let x = self.direction(x);
        self.entity(format_args!("AXIS2_PLACEMENT_3D('',#{at},#{normal},#{x})"))
    }

    fn vertex(&mut self, at: [f64; 3]) -> (usize, usize) {
        let point = self.point(at);
        (
            self.entity(format_args!("VERTEX_POINT('',#{point})")),
            point,
        )
    }

    fn line(&mut self, start: (usize, usize), end: (usize, usize), along: [f64; 3]) -> usize {
        let direction = self.direction(along);
        let vector = self.entity(format_args!("VECTOR('',#{direction},1.)"));
        let line = self.entity(format_args!("LINE('',#{},#{vector})", start.1));
        self.edge(start.0, end.0, line)
    }

    fn edge(&mut self, a: usize, b: usize, curve: usize) -> usize {
        self.entity(format_args!("EDGE_CURVE('',#{a},#{b},#{curve},.T.)"))
    }

    fn bound(&mut self, edges: impl IntoIterator<Item = (usize, bool)>, outer: bool) -> usize {
        let edges: Vec<_> = edges
            .into_iter()
            .map(|(edge, forward)| {
                self.entity(format_args!(
                    "ORIENTED_EDGE('',*,*,#{edge},{})",
                    logical(forward)
                ))
            })
            .collect();
        let edge_loop = self.entity(format_args!("EDGE_LOOP('',{})", list(&edges)));
        let kind = if outer {
            "FACE_OUTER_BOUND"
        } else {
            "FACE_BOUND"
        };
        self.entity(format_args!("{kind}('',#{edge_loop},.T.)"))
    }

    fn face(&mut self, bounds: &[usize], surface: usize, same_sense: bool) -> usize {
        self.entity(format_args!(
            "ADVANCED_FACE('',{},#{surface},{})",
            list(bounds),
            logical(same_sense)
        ))
    }

    fn plane(&mut self, at: [f64; 3], normal: [f64; 3], x: [f64; 3]) -> usize {
        let axis = self.axis(at, normal, x);
        self.entity(format_args!("PLANE('',#{axis})"))
    }

    fn solid(&mut self, name: &str, faces: &[usize]) -> usize {
        let shell = self.entity(format_args!("CLOSED_SHELL('',{})", list(faces)));
        self.entity(format_args!("MANIFOLD_SOLID_BREP('{name}',#{shell})"))
    }

    fn faceted(&mut self, body: &FacetedBody) -> usize {
        let vertices = body
            .vertices
            .iter()
            .map(|&point| self.vertex(point))
            .collect::<Vec<_>>();
        let mut edges = BTreeMap::new();
        let mut faces = Vec::new();
        for &triangle in &body.triangles {
            let border = triangle_edges(triangle).map(|(a, b)| {
                let edge = edges.entry(edge_key(a, b)).or_insert_with(|| {
                    let (start, end) = edge_key(a, b);
                    let along = direction(subtract(body.vertices[end], body.vertices[start]));
                    self.line(vertices[start], vertices[end], along)
                });
                (*edge, a < b)
            });
            let [a, b, c] = triangle.map(|index| body.vertices[index]);
            let x = direction(subtract(b, a));
            let normal = direction(cross(subtract(b, a), subtract(c, a)));
            let plane = self.plane(a, normal, x);
            let border = self.bound(border, true);
            faces.push(self.face(&[border], plane, true));
        }
        self.solid(&body.name, &faces)
    }

    fn product(&mut self, solids: &[usize]) {
        let app = self
            .entity("APPLICATION_CONTEXT('core data for automotive mechanical design processes')");
        self.entity(format_args!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"));
        let product_context = self.entity(format_args!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
        let product = self.entity(format_args!(
            "PRODUCT('Board','Board','',(#{product_context}))"
        ));
        let formation = self.entity(format_args!(
            "PRODUCT_DEFINITION_FORMATION('','',#{product})"
        ));
        let design = self.entity(format_args!(
            "PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"
        ));
        let definition = self.entity(format_args!(
            "PRODUCT_DEFINITION('design','',#{formation},#{design})"
        ));
        let shape = self.entity(format_args!(
            "PRODUCT_DEFINITION_SHAPE('','',#{definition})"
        ));
        let length = self.entity("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))");
        let angle = self.entity("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))");
        let solid_angle = self.entity("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())");
        let accuracy = self.entity(format_args!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.000001),#{length},'distance_accuracy_value','')"));
        let context = self.entity(format_args!("(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{accuracy}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{length},#{angle},#{solid_angle}))REPRESENTATION_CONTEXT('',''))"));
        let representation = self.entity(format_args!(
            "ADVANCED_BREP_SHAPE_REPRESENTATION('',{},#{context})",
            list(solids)
        ));
        self.entity(format_args!(
            "SHAPE_DEFINITION_REPRESENTATION(#{shape},#{representation})"
        ));
    }
}

fn real(value: f64) -> String {
    format!("{value:.9}")
}

fn xyz([x, y, z]: [f64; 3]) -> String {
    format!("({},{},{})", real(x), real(y), real(z))
}

fn logical(value: bool) -> &'static str {
    if value { ".T." } else { ".F." }
}

fn list(ids: &[usize]) -> String {
    format!(
        "({})",
        ids.iter()
            .map(|id| format!("#{id}"))
            .collect::<Vec<_>>()
            .join(",")
    )
}

pub(super) fn encode(
    [width, depth]: [f64; 2],
    height: f64,
    holes: &[([f64; 2], f64)],
    components: &[Envelope],
    models: &[FacetedBody],
) -> String {
    let mut step = Step {
        text: HEADER.into(),
        next: 1,
    };
    let corners = [[0.0, 0.0], [width, 0.0], [width, depth], [0.0, depth]];
    let z_up = [0.0, 0.0, 1.0];
    let x_right = [1.0, 0.0, 0.0];
    let along = [x_right, [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]];
    let mut faces = Vec::new();
    let vertices = [0.0, height].map(|z| corners.map(|[x, y]| step.vertex([x, y, z])));
    let edges = vertices.map(|vertices| {
        std::array::from_fn::<_, 4, _>(|i| step.line(vertices[i], vertices[(i + 1) % 4], along[i]))
    });
    let risers: [_; 4] = std::array::from_fn(|i| step.line(vertices[0][i], vertices[1][i], z_up));
    for i in 0..4 {
        let j = (i + 1) % 4;
        let [x, y] = corners[i];
        let [dx, dy, _] = along[i];
        let surface = step.plane([x, y, 0.0], [dy, -dx, 0.0], along[i]);
        let bound = step.bound(
            [
                (edges[0][i], true),
                (risers[j], true),
                (edges[1][i], false),
                (risers[i], false),
            ],
            true,
        );
        faces.push(step.face(&[bound], surface, true));
    }
    let mut bottom = vec![step.bound(edges[0].into_iter().rev().map(|edge| (edge, false)), true)];
    let mut top = vec![step.bound(edges[1].into_iter().map(|edge| (edge, true)), true)];
    for &([x, y], radius) in holes {
        let verts = [0.0, height].map(|z| {
            [
                step.vertex([x + radius, y, z]),
                step.vertex([x - radius, y, z]),
            ]
        });
        let circles = [0.0, height].map(|z| {
            let axis = step.axis([x, y, z], z_up, x_right);
            step.entity(format_args!("CIRCLE('',#{axis},{})", real(radius)))
        });
        let arcs = std::array::from_fn::<_, 2, _>(|layer| {
            [0, 1].map(|i| step.edge(verts[layer][i].0, verts[layer][1 - i].0, circles[layer]))
        });
        let seams = [0, 1].map(|i| step.line(verts[0][i], verts[1][i], z_up));
        bottom.push(step.bound(arcs[0].into_iter().map(|edge| (edge, true)), false));
        top.push(step.bound(arcs[1].into_iter().rev().map(|edge| (edge, false)), false));
        for i in 0..2 {
            let radial = if i == 0 { x_right } else { [-1.0, 0.0, 0.0] };
            let axis = step.axis([x, y, 0.0], z_up, radial);
            let surface = step.entity(format_args!(
                "CYLINDRICAL_SURFACE('',#{axis},{})",
                real(radius)
            ));
            let bound = step.bound(
                [
                    (arcs[0][i], false),
                    (seams[i], true),
                    (arcs[1][i], true),
                    (seams[1 - i], false),
                ],
                true,
            );
            faces.push(step.face(&[bound], surface, false));
        }
    }
    let underside = step.plane([0.0; 3], [0.0, 0.0, -1.0], x_right);
    let upperside = step.plane([0.0, 0.0, height], z_up, x_right);
    faces.push(step.face(&bottom, underside, true));
    faces.push(step.face(&top, upperside, true));
    let mut solids = vec![step.solid("Board", &faces)];
    for component in components {
        let faces = extrusion_faces(&mut step, component);
        solids.push(step.solid(&component.name, &faces));
    }
    solids.extend(models.iter().map(|model| step.faceted(model)));
    step.product(&solids);
    step.text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    step.text
}

pub(super) fn encode_profile(
    height: f64,
    contours: &[Vec<[f64; 2]>],
    holes: &[([f64; 2], f64)],
    components: &[Envelope],
    models: &[FacetedBody],
) -> String {
    let mut step = Step {
        text: HEADER.into(),
        next: 1,
    };
    let z_up = [0.0, 0.0, 1.0];
    let x_right = [1.0, 0.0, 0.0];
    let mut layers = Vec::with_capacity(contours.len());
    for contour in contours {
        let contour = contour.strip_suffix(&[contour[0]]).unwrap_or(contour);
        let lower: Vec<_> = contour
            .iter()
            .map(|&[x, y]| step.vertex([x, y, 0.0]))
            .collect();
        let upper: Vec<_> = contour
            .iter()
            .map(|&[x, y]| step.vertex([x, y, height]))
            .collect();
        let bottom = (0..contour.len())
            .map(|index| {
                let [x, y] = contour[index];
                let [next_x, next_y] = contour[(index + 1) % contour.len()];
                step.line(
                    lower[index],
                    lower[(index + 1) % contour.len()],
                    [next_x - x, next_y - y, 0.0],
                )
            })
            .collect::<Vec<_>>();
        let top = (0..contour.len())
            .map(|index| {
                let [x, y] = contour[index];
                let [next_x, next_y] = contour[(index + 1) % contour.len()];
                step.line(
                    upper[index],
                    upper[(index + 1) % contour.len()],
                    [next_x - x, next_y - y, 0.0],
                )
            })
            .collect::<Vec<_>>();
        let risers = (0..contour.len())
            .map(|index| step.line(lower[index], upper[index], z_up))
            .collect::<Vec<_>>();
        layers.push((bottom, top, risers));
    }

    let mut faces = Vec::new();
    for (contour_index, contour) in contours.iter().enumerate() {
        let contour = contour.strip_suffix(&[contour[0]]).unwrap_or(contour);
        let (bottom, top, risers) = &layers[contour_index];
        for index in 0..contour.len() {
            let next = (index + 1) % contour.len();
            let [x, y] = contour[index];
            let [next_x, next_y] = contour[next];
            let dx = next_x - x;
            let dy = next_y - y;
            let length = dx.hypot(dy);
            let direction = [dx / length, dy / length, 0.0];
            let normal_sign = if contour_index == 0 { 1.0 } else { -1.0 };
            let surface = step.plane(
                [x, y, 0.0],
                [normal_sign * dy / length, -normal_sign * dx / length, 0.0],
                direction,
            );
            let bound = step.bound(
                [
                    (bottom[index], true),
                    (risers[next], true),
                    (top[index], false),
                    (risers[index], false),
                ],
                true,
            );
            faces.push(step.face(&[bound], surface, true));
        }
    }

    let (outer_bottom, outer_top, _) = &layers[0];
    let mut bottom = vec![step.bound(
        outer_bottom.iter().rev().copied().map(|edge| (edge, false)),
        true,
    )];
    let mut top = vec![step.bound(outer_top.iter().copied().map(|edge| (edge, true)), true)];
    for (cutout_bottom, cutout_top, _) in layers.iter().skip(1) {
        bottom.push(step.bound(
            cutout_bottom.iter().copied().map(|edge| (edge, true)),
            false,
        ));
        top.push(step.bound(
            cutout_top.iter().rev().copied().map(|edge| (edge, false)),
            false,
        ));
    }
    for &([x, y], radius) in holes {
        let verts = [0.0, height].map(|z| {
            [
                step.vertex([x + radius, y, z]),
                step.vertex([x - radius, y, z]),
            ]
        });
        let circles = [0.0, height].map(|z| {
            let axis = step.axis([x, y, z], z_up, x_right);
            step.entity(format_args!("CIRCLE('',#{axis},{})", real(radius)))
        });
        let arcs = std::array::from_fn::<_, 2, _>(|layer| {
            [0, 1].map(|index| {
                step.edge(
                    verts[layer][index].0,
                    verts[layer][1 - index].0,
                    circles[layer],
                )
            })
        });
        let seams = [0, 1].map(|index| step.line(verts[0][index], verts[1][index], z_up));
        bottom.push(step.bound(arcs[0].iter().copied().map(|edge| (edge, true)), false));
        top.push(step.bound(
            arcs[1].iter().rev().copied().map(|edge| (edge, false)),
            false,
        ));
        for index in 0..2 {
            let radial = if index == 0 {
                x_right
            } else {
                [-1.0, 0.0, 0.0]
            };
            let axis = step.axis([x, y, 0.0], z_up, radial);
            let surface = step.entity(format_args!(
                "CYLINDRICAL_SURFACE('',#{axis},{})",
                real(radius)
            ));
            let bound = step.bound(
                [
                    (arcs[0][index], false),
                    (seams[index], true),
                    (arcs[1][index], true),
                    (seams[1 - index], false),
                ],
                true,
            );
            faces.push(step.face(&[bound], surface, false));
        }
    }
    let underside = step.plane([0.0; 3], [0.0, 0.0, -1.0], x_right);
    let upperside = step.plane([0.0, 0.0, height], z_up, x_right);
    faces.push(step.face(&bottom, underside, true));
    faces.push(step.face(&top, upperside, true));
    let mut solids = vec![step.solid("Board", &faces)];
    for component in components {
        let faces = extrusion_faces(&mut step, component);
        solids.push(step.solid(&component.name, &faces));
    }
    solids.extend(models.iter().map(|model| step.faceted(model)));
    step.product(&solids);
    step.text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    step.text
}

fn extrusion_faces(step: &mut Step, envelope: &Envelope) -> Vec<usize> {
    let corners = envelope.corners;
    let z_up = [0.0, 0.0, 1.0];
    let along = (0..4)
        .map(|index| {
            let next = (index + 1) % 4;
            let [x, y] = corners[index];
            let [next_x, next_y] = corners[next];
            let length = (next_x - x).hypot(next_y - y);
            [(next_x - x) / length, (next_y - y) / length, 0.0]
        })
        .collect::<Vec<_>>();
    let vertices =
        [envelope.low, envelope.high].map(|z| corners.map(|[x, y]| step.vertex([x, y, z])));
    let edges = vertices.map(|vertices| {
        std::array::from_fn::<_, 4, _>(|index| {
            step.line(vertices[index], vertices[(index + 1) % 4], along[index])
        })
    });
    let risers = std::array::from_fn::<_, 4, _>(|index| {
        step.line(vertices[0][index], vertices[1][index], z_up)
    });
    let mut faces = Vec::new();
    for index in 0..4 {
        let next = (index + 1) % 4;
        let [x, y] = corners[index];
        let [dx, dy, _] = along[index];
        let surface = step.plane([x, y, envelope.low], [dy, -dx, 0.0], along[index]);
        let bound = step.bound(
            [
                (edges[0][index], true),
                (risers[next], true),
                (edges[1][index], false),
                (risers[index], false),
            ],
            true,
        );
        faces.push(step.face(&[bound], surface, true));
    }
    let bottom = step.bound(
        edges[0].iter().rev().copied().map(|edge| (edge, false)),
        true,
    );
    let top = step.bound(edges[1].iter().copied().map(|edge| (edge, true)), true);
    let underside = step.plane(
        [corners[0][0], corners[0][1], envelope.low],
        [0.0, 0.0, -1.0],
        [1.0, 0.0, 0.0],
    );
    let upperside = step.plane(
        [corners[0][0], corners[0][1], envelope.high],
        z_up,
        [1.0, 0.0, 0.0],
    );
    faces.push(step.face(&[bottom], underside, true));
    faces.push(step.face(&[top], upperside, true));
    faces
}
