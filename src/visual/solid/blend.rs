mod dna;
mod layout;

use super::indexed;
use crate::model::Result;
use crate::visual::scene::{Mesh, Scene};
use dna::{Record, Schema};
use std::collections::BTreeMap;

type Address = u64;
const DATA: &[u8; 4] = b"DATA";
const SCENE: Address = 1;
const COLLECTION: Address = 2;
const VIEW_LAYER: Address = 3;
const SCREEN: Address = 4;
const TOOL_SETTINGS: Address = 5;
const WINDOW_MANAGER: Address = 6;
const WINDOW: Address = 7;
const WORKSPACE: Address = 8;
const WORKSPACE_HOOK: Address = 9;
const WORKSPACE_LAYOUT: Address = 10;
const WORKSPACE_RELATION: Address = 11;
const STEREO_FORMAT: Address = 12;
const MATERIAL_START: Address = 16;
const MESH_START: Address = 256;
const MESH_STRIDE: Address = 32;

struct File(Vec<u8>);

impl File {
    fn block(
        &mut self,
        tag: &[u8; 4],
        old: Address,
        kind: u32,
        count: u32,
        bytes: &[u8],
    ) -> Result<()> {
        self.0.extend(tag);
        self.0.extend(u32::try_from(bytes.len())?.to_le_bytes());
        self.0.extend(old.to_le_bytes());
        self.0.extend(kind.to_le_bytes());
        self.0.extend(count.to_le_bytes());
        self.0.extend(bytes);
        Ok(())
    }

    fn record(&mut self, tag: &[u8; 4], address: Address, record: Record<'_>) -> Result<()> {
        self.block(tag, address, record.kind(), 1, &record.data)
    }
}

pub(super) fn encode(scene: &Scene) -> Result<Vec<u8>> {
    let schema = Schema::new();
    let mut file = File(b"BLENDER-v303".to_vec());
    let mut global = schema.record("FileGlobal");
    global.set("subvstr[4]", b"   6");
    global.set("subversion", 6u16.to_le_bytes());
    global.set("minversion", 300u16.to_le_bytes());
    global.set("minsubversion", 43u16.to_le_bytes());
    global.set("*curscreen", SCREEN.to_le_bytes());
    global.set("*curscene", SCENE.to_le_bytes());
    global.set("*cur_view_layer", VIEW_LAYER.to_le_bytes());
    file.record(b"GLOB", 0, global)?;
    write_workspace(&mut file, &schema)?;
    write_scene(&mut file, &schema, scene.meshes.len())?;
    for (i, material) in scene.materials.iter().enumerate() {
        let mut record = schema.record("Material");
        record.set("id", id(&schema, "MA", &material.name));
        for (channel, value) in ["r", "g", "b", "a"].into_iter().zip(material.color) {
            record.set(channel, value.to_le_bytes());
        }
        record.set("roughness", 0.65f32.to_le_bytes());
        record.set("metallic", material.metallic.to_le_bytes());
        record.set("spec", 0.5f32.to_le_bytes());
        record.set("pr_type", [1]);
        file.record(b"MA\0\0", MATERIAL_START + i as Address, record)?;
    }
    for (index, mesh) in scene.meshes.iter().enumerate() {
        write_mesh(&mut file, &schema, mesh, index)?;
    }
    file.block(b"DNA1", 0, 0, 1, &schema.dna())?;
    file.block(b"ENDB", 0, 0, 0, &[])?;
    Ok(file.0)
}

fn id(schema: &Schema, prefix: &str, name: &str) -> Vec<u8> {
    let mut id = schema.record("ID");
    let name = format!("{prefix}{name}");
    id.set("name[66]", &name.as_bytes()[..name.floor_char_boundary(65)]);
    id.set("us", 1i32.to_le_bytes());
    id.data
}

fn floats(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn list(schema: &Schema, first: Address, last: Address) -> Vec<u8> {
    let mut record = schema.record("ListBase");
    record.set("*first", first.to_le_bytes());
    record.set("*last", last.to_le_bytes());
    record.data
}

fn mesh_address(number: usize) -> Address {
    MESH_START + MESH_STRIDE * number as Address
}

fn write_workspace(file: &mut File, schema: &Schema) -> Result<()> {
    let mut screen = schema.record("bScreen");
    screen.set("id", id(schema, "SR", "Etchline"));
    screen.set("winid", 1u16.to_le_bytes());
    file.record(b"SN\0\0", SCREEN, screen)?;

    let mut workspace = schema.record("WorkSpace");
    workspace.set("id", id(schema, "WS", "Etchline"));
    workspace.set("layouts", list(schema, WORKSPACE_LAYOUT, WORKSPACE_LAYOUT));
    workspace.set(
        "hook_layout_relations",
        list(schema, WORKSPACE_RELATION, WORKSPACE_RELATION),
    );
    file.record(b"WS\0\0", WORKSPACE, workspace)?;
    let mut layout = schema.record("WorkSpaceLayout");
    layout.set("*screen", SCREEN.to_le_bytes());
    layout.set("name[64]", b"Etchline");
    file.record(DATA, WORKSPACE_LAYOUT, layout)?;
    let mut relation = schema.record("WorkSpaceDataRelation");
    relation.set("*value", WORKSPACE_LAYOUT.to_le_bytes());
    relation.set("parentid", 1u32.to_le_bytes());
    file.record(DATA, WORKSPACE_RELATION, relation)?;

    let mut manager = schema.record("wmWindowManager");
    manager.set("id", id(schema, "WM", "WinMan"));
    manager.set("windows", list(schema, WINDOW, WINDOW));
    manager.set("file_saved", 1u16.to_le_bytes());
    file.record(b"WM\0\0", WINDOW_MANAGER, manager)?;
    let mut window = schema.record("wmWindow");
    window.set("*scene", SCENE.to_le_bytes());
    window.set("*screen", SCREEN.to_le_bytes());
    window.set("*workspace_hook", WORKSPACE_HOOK.to_le_bytes());
    window.set("*stereo3d_format", STEREO_FORMAT.to_le_bytes());
    window.set("view_layer_name[64]", b"ViewLayer");
    window.set("winid", 1u32.to_le_bytes());
    file.record(DATA, WINDOW, window)?;
    let mut hook = schema.record("WorkSpaceInstanceHook");
    hook.set("*active", WORKSPACE.to_le_bytes());
    file.record(DATA, WORKSPACE_HOOK, hook)?;
    file.record(DATA, STEREO_FORMAT, schema.record("Stereo3dFormat"))
}

fn write_scene(file: &mut File, schema: &Schema, count: usize) -> Result<()> {
    let mut scene = schema.record("Scene");
    scene.set("id", id(schema, "SC", "Etchline"));
    scene.set("*toolsettings", TOOL_SETTINGS.to_le_bytes());
    scene.set("view_layers", list(schema, VIEW_LAYER, VIEW_LAYER));
    scene.set("*master_collection", COLLECTION.to_le_bytes());
    let mut units = schema.record("UnitSettings");
    units.set("scale_length", 1.0f32.to_le_bytes());
    units.set("system", [1]); // Metric, one meter per scene unit.
    units.set("length_unit", [6]); // Millimeters in the user interface.
    units.set("mass_unit", [2]);
    units.set("time_unit", [3]);
    scene.set("unit", units.data);
    let mut cursor = schema.record("View3DCursor");
    cursor.set("rotation_quaternion[4]", floats(&[1.0, 0.0, 0.0, 0.0]));
    scene.set("cursor", cursor.data);
    let mut render = schema.record("RenderData");
    render.set("engine[32]", b"BLENDER_EEVEE");
    for (key, value) in [
        ("cfra", 1i32),
        ("sfra", 1),
        ("efra", 250),
        ("xsch", 1920),
        ("ysch", 1080),
    ] {
        render.set(key, value.to_le_bytes());
    }
    for key in ["xasp", "yasp"] {
        render.set(key, 1.0f32.to_le_bytes());
    }
    render.set("size", 100u16.to_le_bytes());
    render.set("frs_sec", 24u16.to_le_bytes());
    scene.set("r", render.data);
    let mut view_settings = schema.record("ColorManagedViewSettings");
    view_settings.set("look[64]", b"None");
    view_settings.set("view_transform[64]", b"Standard");
    view_settings.set("gamma", 1.0f32.to_le_bytes());
    scene.set("view_settings", view_settings.data);
    let mut display_settings = schema.record("ColorManagedDisplaySettings");
    display_settings.set("display_device[64]", b"sRGB");
    scene.set("display_settings", display_settings.data);
    file.record(b"SC\0\0", SCENE, scene)?;

    let mut tools = schema.record("ToolSettings");
    tools.set("vgroup_weight", 1.0f32.to_le_bytes());
    tools.set("selectmode", [1]);
    file.record(DATA, TOOL_SETTINGS, tools)?;

    let last = mesh_address(count - 1);
    let mut collection = schema.record("Collection");
    let mut collection_id = schema.record("ID");
    collection_id.set("name[66]", b"GRScene Collection");
    collection_id.set("flag", 4u16.to_le_bytes());
    collection_id.set("us", 1u32.to_le_bytes());
    collection.set("id", collection_id.data);
    collection.set("gobject", list(schema, MESH_START + 2, last + 2));
    collection.set("flag", 0x2000u16.to_le_bytes()); // Embedded master collection.
    collection.set("color_tag", (-1i16).to_le_bytes());
    file.record(DATA, COLLECTION, collection)?;

    let mut view = schema.record("ViewLayer");
    view.set("name[64]", b"ViewLayer");
    view.set("object_bases", list(schema, MESH_START + 3, last + 3));
    view.set("*basact", (MESH_START + 3).to_le_bytes());
    view.set("flag", 5u16.to_le_bytes());
    view.set("layflag", 0x7fffu32.to_le_bytes());
    view.set("passflag", 1u32.to_le_bytes());
    view.set("pass_alpha_threshold", 0.5f32.to_le_bytes());
    file.record(DATA, VIEW_LAYER, view)?;
    for index in 0..count {
        let base = mesh_address(index);
        let object_id = base;
        for (kind, pointer, address, offset) in [
            ("CollectionObject", "*ob", base + 2, 2),
            ("Base", "*object", base + 3, 3),
        ] {
            let mut link = schema.record(kind);
            if index > 0 {
                link.set("*prev", (mesh_address(index - 1) + offset).to_le_bytes());
            }
            if index + 1 < count {
                link.set("*next", (mesh_address(index + 1) + offset).to_le_bytes());
            }
            link.set(pointer, object_id.to_le_bytes());
            if kind == "Base" {
                link.set("flag", 0xd6u16.to_le_bytes());
            }
            file.record(DATA, address, link)?;
        }
    }
    Ok(())
}

fn write_mesh(file: &mut File, schema: &Schema, mesh: &Mesh, index: usize) -> Result<()> {
    let base = mesh_address(index);
    let [
        object_id,
        mesh_id,
        _,
        _,
        object_mat_id,
        mat_bits_id,
        mesh_mat_id,
    ] = std::array::from_fn(|i| base + i as Address);
    let mut object = schema.record("Object");
    object.set("id", id(schema, "OB", &mesh.name));
    object.set("*data", mesh_id.to_le_bytes());
    object.set("**mat", object_mat_id.to_le_bytes());
    object.set("*matbits", mat_bits_id.to_le_bytes());
    for field in ["size[3]", "dscale[3]"] {
        object.set(field, floats(&[1.0, 1.0, 1.0]));
    }
    for field in ["quat[4]", "dquat[4]"] {
        object.set(field, floats(&[1.0, 0.0, 0.0, 0.0]));
    }
    object.set("type", 1u16.to_le_bytes());
    object.set("rotmode", 1u16.to_le_bytes());
    object.set("totcol", 1u32.to_le_bytes());
    object.set("actcol", 1u32.to_le_bytes());
    object.set("dt", [5]);
    file.record(b"OB\0\0", object_id, object)?;
    file.block(DATA, object_mat_id, 0, 1, &[0; 8])?;
    file.block(DATA, mat_bits_id, 0, 1, &[0; 4])?;

    let (vertices, faces) = indexed(&mesh.triangles)?;
    let mut edge_map = BTreeMap::new();
    let mut edge_data = Vec::new();
    let mut loops = Vec::new();
    let mut polygons = Vec::new();
    let mut vertex_data = Vec::new();
    for point in &vertices {
        let mut vertex = schema.record("MVert");
        vertex.set(
            "co[3]",
            floats(&point.map(|coordinate| coordinate / 1000.0)),
        );
        vertex_data.extend(vertex.data);
    }
    for [a, b, c] in &faces {
        let mut polygon = schema.record("MPoly");
        polygon.set("loopstart", u32::try_from(loops.len() / 8)?.to_le_bytes());
        polygon.set("totloop", 3u32.to_le_bytes());
        polygons.extend(polygon.data);
        for (&a, &b) in [(a, b), (b, c), (c, a)] {
            let next = edge_map.len();
            let edge = edge_map.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let mut edge = schema.record("MEdge");
                edge.set("v1", (a as u32).to_le_bytes());
                edge.set("v2", (b as u32).to_le_bytes());
                edge.set("flag", 0x23u16.to_le_bytes());
                edge_data.extend(edge.data);
                next
            });
            let mut corner = schema.record("MLoop");
            corner.set("v", u32::try_from(a)?.to_le_bytes());
            corner.set("e", u32::try_from(*edge)?.to_le_bytes());
            loops.extend(corner.data);
        }
    }
    let mut record = schema.record("Mesh");
    record.set("id", id(schema, "ME", &mesh.name));
    record.set("**mat", mesh_mat_id.to_le_bytes());
    record.set("totcol", 1u16.to_le_bytes());
    let mut direct = File(Vec::new());
    direct.block(
        DATA,
        mesh_mat_id,
        0,
        1,
        &(MATERIAL_START + mesh.material as Address).to_le_bytes(),
    )?;
    for (slot, (domain, pointer, total, kind, layer, name, data, size)) in [
        (
            "vdata",
            "*mvert",
            "totvert",
            "MVert",
            0u32,
            "",
            vertex_data,
            16u32,
        ),
        ("edata", "*medge", "totedge", "MEdge", 3, "", edge_data, 12),
        (
            "pdata",
            "*mpoly",
            "totpoly",
            "MPoly",
            25,
            "NGon Face",
            polygons,
            12,
        ),
        (
            "ldata",
            "*mloop",
            "totloop",
            "MLoop",
            26,
            "NGon Face-Vertex",
            loops,
            8,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let layer_id = base + 8 + slot as Address * 2;
        let data_id = layer_id + 1;
        let mut custom = schema.record("CustomData");
        custom.set("*layers", layer_id.to_le_bytes());
        custom.set("totlayer", 1u32.to_le_bytes());
        custom.set("maxlayer", 1u32.to_le_bytes());
        custom.set("totsize", size.to_le_bytes());
        record.set(domain, custom.data);
        record.set(pointer, data_id.to_le_bytes());
        let count = u32::try_from(data.len() / size as usize)?;
        record.set(total, count.to_le_bytes());
        let mut description = schema.record("CustomDataLayer");
        description.set("*data", data_id.to_le_bytes());
        description.set("name[64]", name.as_bytes());
        description.set("type", layer.to_le_bytes());
        direct.record(DATA, layer_id, description)?;
        direct.block(DATA, data_id, schema.record(kind).kind(), count, &data)?;
    }
    file.record(b"ME\0\0", mesh_id, record)?;
    file.0.extend(direct.0);
    Ok(())
}
