pub(crate) mod capability_diff;
pub(crate) mod diagnostics;
mod operations;
mod responses;

use crate::engine::Engine;
use crate::model::Result;
use operations::{Operations, Ticket};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, Write};
use std::sync::{Arc, OnceLock, mpsc};

pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

const PROTOCOL: &str = "2025-11-25";
pub(crate) const TOOL_RESPONSE_VERSION: u64 = 1;
const TOOL_RESPONSE_VERSION_KEY: &str = "com.github.sgohils.etchline/version";
const TOOL_RECOVERY_KEY: &str = "com.github.sgohils.etchline/recoveryAction";
const OPERATION_ID_KEY: &str = "com.github.sgohils.etchline/operationId";

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn edit(op: &str, properties: Value, required: &[&str]) -> Value {
    let mut schema = object(properties, required);
    schema["properties"]["op"] = json!({"const":op});
    schema["required"]
        .as_array_mut()
        .expect("array")
        .push(json!("op"));
    schema
}

fn full_tools() -> &'static Value {
    static DISCOVERY: OnceLock<Value> = OnceLock::new();
    DISCOVERY.get_or_init(build_full_tools)
}

fn edit_name(schema: &Value) -> &str {
    schema["properties"]["op"]["const"]
        .as_str()
        .expect("documented edit name")
}

pub(super) fn edit_schema(op: &str) -> Option<&'static Value> {
    full_tools()["tools"].as_array()?.iter().find(|tool|tool["name"]=="apply")?
        ["inputSchema"]["properties"]["edits"]["items"]["oneOf"]
        .as_array()?.iter().find(|schema|edit_name(schema)==op)
}

fn edit_registry(shapes: Vec<Value>) -> Value {
    let mut names = BTreeSet::new();
    for shape in &shapes {
        let name = edit_name(shape);
        assert!(names.insert(name), "duplicate edit operation {name}");
    }
    json!({"type":"array","maxItems":crate::engine::MAX_BATCH_EDITS,"items":{"oneOf":shapes}})
}

fn build_full_tools() -> Value {
    let coupon_point_um = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":-200000,"maximum":200000}});
    let point = json!({"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2});
    let sheet_point = json!({"type":"array","items":{"type":"integer","minimum":-1000000,
        "maximum":1000000},"minItems":2,"maxItems":2,"description":"Schematic SVG units"});
    let net_name = json!({"type":"string","maxLength":64,"pattern":"^[a-zA-Z0-9_-]+[+]?$"});
    let name = json!({"type":"string","pattern":"^[a-zA-Z0-9_-]{1,64}$"});
    let qualified = json!({"type":"string","pattern":"^[a-zA-Z0-9_-]{1,64}:[a-zA-Z0-9_-]{1,64}$"});
    let part = json!({"anyOf":[name,qualified]});
    let text = json!({"type":"string"});
    let dimension = json!({"type":"number","exclusiveMinimum":0});
    let revision = json!({"type":"integer","minimum":0});
    let library_rev = json!({"type":"integer","minimum":1});
    let side = json!({"enum":["top","bottom"]});
    let rotation = json!({"enum":[0,90,180,270]});
    let component_rotation = json!({"type":"number","minimum":0,"exclusiveMaximum":360});
    let boolean = json!({"type":"boolean"});
    let catalog = json!({"type":"integer","minimum":0,"maximum":15});
    let verification = json!({"enum":["unverified","source_checked"]});
    let lifecycle = json!({"enum":["active","retired","obsolete"]});
    let electrical = json!({"type":"object","additionalProperties":text});
    let key = object(
        json!({"namespace":name,"part":name,"revision":library_rev}),
        &["namespace", "part", "revision"],
    );
    let metadata = object(
        json!({"manufacturer_part_number":text,"package":text,"package_family":text,"lifecycle":lifecycle,
            "manufacturer":text,"supplier_sku":text,
            "package_height_um":{"type":"integer","minimum":1},
            "electrical":electrical,"verification":verification,"sources":{"type":"array",
                "items":object(json!({"document":text,"revision":text}), &["document"])},
            "qualification":object(json!({"drawing":object(json!({"document":text,"revision":text}), &["document"]),
                "footprint_revision":library_rev,"reviewer":text,
                "permitted_package_families":{"type":"array","uniqueItems":true,"items":text}}), &["drawing","footprint_revision","reviewer"]),
            "replacements":{"type":"array","maxItems":32,"items":object(json!({
                "key":key,"reason":{"type":"string","minLength":1,"maxLength":256},
                "package_compatible":{"type":"boolean"},"pin_compatible":{"type":"boolean"},
                "electrical_differences":{"type":"array","maxItems":32,"items":{"type":"string","minLength":1,"maxLength":128}}}), &["key","reason"])}
        }),
        &[],
    );
    let endpoints =
        |kind| json!({"type":"array","minItems":1,"items":{"type":"string","description":kind}});
    let pads = endpoints("COMPONENT.PAD");
    let pins = endpoints("COMPONENT.PIN");
    let symbol_pin = object(
        json!({"number":name,"label":text,"pad":name,"at":sheet_point,
        "kind":{"enum":["unknown","passive","input","output","bidirectional","power_in","power_out","no_connect"]},
        "required":boolean}),
        &["number", "label", "at"],
    );
    let settings = object(
        json!({"mask_expansion":{"type":"number"},"mask_expansion_top":{"type":"number"},
        "mask_expansion_bottom":{"type":"number"},"paste_expansion":{"type":"number"},
        "paste_expansion_top":{"type":"number"},"paste_expansion_bottom":{"type":"number"},
        "paste_margin_ratio":{"type":"number","minimum":-0.5,"maximum":1},
        "mask_enabled":boolean,"paste_enabled":boolean}),
        &[],
    );
    let slot = object(
        json!({"center":point,"width":dimension,"length":dimension,"rotation":{"type":"number"}}),
        &["center", "width", "length"],
    );
    let land = object(
        json!({"size":{"type":"array","items":dimension,"minItems":2,"maxItems":2},
        "corner_radius":{"type":"number","minimum":0},"rotation":{"type":"number"},
        "trapezoid_delta":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2},
        "polygon":{"type":"array","minItems":3,"items":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2}}}),
        &[],
    );
    let mut land = land;
    land["oneOf"] = json!([{"required":["size"],"not":{"required":["polygon"]}},
        {"required":["polygon"],"not":{"required":["size"]}}]);
    let mut pad = object(
        json!({"at":point,"end":point,"diameter":dimension,"shape":land,"drill":dimension,"drill_offset":point,"slot":slot,"apertures":settings}),
        &["at"],
    );
    pad["oneOf"] =
        json!([{"required":["diameter"]},{"required":["shape"],"not":{"required":["end"]}}]);
    let rectangle = object(json!({"min":point,"max":point}), &["min", "max"]);
    let unit = json!({"enum":["mm","mil"]});
    let measured_point = object(json!({"unit":unit,"value":point}), &["unit", "value"]);
    let measured_offset = object(json!({"unit":unit,"offset":point}), &["unit", "offset"]);
    let pad_anchor = object(json!({"anchor_pad":text}), &["anchor_pad"]);
    let measured_rotation = object(json!({"degrees":{"type":"number"}}), &["degrees"]);
    let rotation_center = object(
        json!({"rotation_center":measured_point}),
        &["rotation_center"],
    );
    let movement = json!({"id":name,"at":{"oneOf":[point,measured_point,measured_offset,pad_anchor,rotation_center]},"datum":name,"preserve_routing":boolean,"rotation":{"oneOf":[component_rotation,measured_rotation]},"side":side});
    let copper_ids = json!({"type":"array","minItems":1,"items":{"type":"string","pattern":"^(track|via)/[a-zA-Z0-9_-]{1,64}$"}});
    let assembly_metadata = object(
        json!({"manufacturer":text,"manufacturer_part_number":text,
        "supplier_sku":text,"package_height_mm":dimension}),
        &[],
    );
    let assembly_metadata_field =
        json!({"enum":["manufacturer","manufacturer_part_number","supplier_sku","package_height"]});
    let footprint = edit(
        "footprint",
        json!({"id":name,"revision":library_rev,"description":text,
        "source":text,"pads":{"type":"object","additionalProperties":pad},
        "pad_numbers":{"type":"object","additionalProperties":{"type":"string","minLength":1}},
        "mechanical_pads":{"type":"array","uniqueItems":true,"items":name},
        "logical_pins":{"type":"object","additionalProperties":{"type":"array","minItems":2,"uniqueItems":true,"items":name}},
        "internal_shorts":{"type":"array","items":{"type":"array","minItems":2,"uniqueItems":true,"items":name}},
        "testability":{"type":"object","additionalProperties":{"enum":["probeable","inaccessible"]}},
        "courtyard_review_note":{"type":"string","minLength":1,"maxLength":512},
        "pin_one_marker":point,
        "review_dimensions":{"type":"object","additionalProperties":{"type":"object","properties":{"from":point,"to":point,"label":{"type":"string","minLength":1,"maxLength":128}},"required":["from","to","label"],"additionalProperties":false}},
        "mechanical_datum":point,
        "insertion_vector":{"type":"array","items":{"type":"integer","enum":[-1,0,1]},"minItems":2,"maxItems":2},
        "certificate_evidence":{"type":"object","additionalProperties":{"type":"string","minLength":1,"maxLength":512}},
        "assembly":{"enum":["smd","through_hole","bare_land","wire_termination"]},
        "metadata":assembly_metadata.clone(),"courtyard":rectangle}),
        &["id", "revision", "description", "source", "pads"],
    );
    let contour = json!({"type":"array","minItems":4,"items":point});
    let profile_segment = json!({"oneOf":[
        {"type":"object","additionalProperties":false,
            "properties":{"type":{"const":"line"},"start":point,"end":point},
            "required":["type","start","end"]},
        {"type":"object","additionalProperties":false,
            "properties":{"type":{"const":"arc"},"start":point,"mid":point,"end":point},
            "required":["type","start","mid","end"]}
    ]});
    let outer_segments = json!({"type":"array","minItems":1,"items":profile_segment});
    let mut board_profile = edit(
        "board_profile",
        json!({"outer":contour,
            "cutouts":{"type":"array","items":contour},"outer_segments":outer_segments,
            "cutout_segments":{"type":"array","items":outer_segments}}),
        &[],
    );
    board_profile["oneOf"] = json!([{"required":["outer"]},{"required":["outer_segments"]}]);
    let polygon = json!({"type":"array","minItems":3,"items":point,
        "description":"Simple closed polygon in mm; repeat the first point or omit the repeated closing vertex."});
    let keepout_restrictions = json!({"type":"object","additionalProperties":false,
    "properties":{
        "tracks":{"type":"boolean","default":true},
        "vias":{"type":"boolean","default":true},
        "pads":{"type":"boolean","default":true},
        "pours":{"type":"boolean","default":true,"description":"When false, ignore this keepout during copper pour filling."},
        "components":{"type":"boolean","default":true,"description":"When false, ignore this keepout for component courtyard placement checks."}
    }});
    let mut keepout = edit(
        "keepout",
        json!({"id":name,"min":point,"max":point,"polygon":polygon,
            "restrictions":keepout_restrictions,"replace":boolean,
            "layers":{"type":"array","minItems":1,"items":name,
                "description":"Selected copper layer names. Omit to apply on the entire stack. Component rules require top or bottom."}}),
        &["id"],
    );
    keepout["oneOf"] = json!([
        {"required":["min","max"],"not":{"required":["polygon"]}},
        {"required":["polygon"],"not":{"anyOf":[{"required":["min"]},{"required":["max"]}]}}
    ]);
    let mut copper_pour = edit(
        "copper_pour",
        json!({"id":name,"net":name,"layer":{"anyOf":[{"enum":["top","bottom"]},name]},"min":point,"max":point,
            "polygon":{"type":"array","minItems":3,"items":point},
            "cutouts":{"type":"array","items":{"type":"array","minItems":3,"items":point},
                "description":"Polygon holes in a named pour. Each contour uses mm coordinates and must lie strictly inside the pour contour."},
            "priority":{"type":"integer","default":0},
            "clearance":dimension,
            "minimum_width":dimension,
            "thermal_fallback":object(json!({"minimum_spokes":{"type":"integer","minimum":1,"maximum":8},
                "pad_decisions":{"type":"object","minProperties":1,"maxProperties":64,
                    "additionalProperties":{"enum":["allow_solid","leave_unresolved"]}}}),
                &["minimum_spokes","pad_decisions"]),
            "island_retention":object(json!({"minimum_area_um2":{"type":"integer","minimum":1},
                "exceptions":{"type":"array","maxItems":64,"items":object(json!({"id":name,"at":point}), &["id","at"])}}),
                &["minimum_area_um2"]),
            "thermal_spokes":{"enum":["axis_aligned","diagonal","both","pad_relative"],"default":"axis_aligned"},
            "pad_overrides":{"type":"object","additionalProperties":{"enum":["solid","thermal"]}},
            "via_connection":{"enum":["solid","thermal"],"default":"solid"},
            "connection":{"enum":["solid","thermal"]},"thermal_gap":dimension,"spoke_width":dimension}),
        &["net", "layer", "connection"],
    );
    copper_pour["oneOf"] = json!([
        {"required":["min","max"],"not":{"required":["polygon"]}},
        {"required":["polygon"],"not":{"anyOf":[{"required":["min"]},{"required":["max"]}]}}
    ]);
    let mut dfm_rule_properties = json!({
        "minimum_trace_width_mm":dimension,
        "minimum_trace_spacing_mm":dimension,
        "minimum_drill_mm":dimension,
        "minimum_annular_ring_mm":dimension,
        "minimum_copper_edge_clearance_mm":dimension,
        "minimum_mask_web_mm":dimension,
        "minimum_copper_web_mm":dimension,
        "minimum_connected_pour_area_um2":{"type":"integer","minimum":1},
        "minimum_thermal_spokes":{"type":"integer","minimum":1,"maximum":8},
        "minimum_paste_web_mm":dimension,
        "stencil_thickness_mm":dimension,
        "minimum_paste_area_ratio":{"type":"number","exclusiveMinimum":0},
        "trace_current_copper_thickness_mm":dimension,
        "trace_current_temperature_rise_c":{"type":"number","exclusiveMinimum":0},
        "microstrip_reference_plane_distance_mm":dimension,
        "microstrip_relative_permittivity":{"type":"number","exclusiveMinimum":1,"maximum":128},
        "stripline_plane_separation_mm":dimension,
        "stripline_relative_permittivity":{"type":"number","exclusiveMinimum":1,"maximum":128},
    });
    let fabrication_rule_properties = json!({
        "minimum_hole_web_mm":dimension,
        "minimum_slot_to_hole_web_mm":dimension,
        "minimum_slot_web_mm":dimension,
        "minimum_drill_profile_setback_mm":dimension,
        "plated_drill_tools_mm":{"type":"array","minItems":1,"maxItems":256,"uniqueItems":true,"items":dimension},
        "mechanical_drill_tools_mm":{"type":"array","minItems":1,"maxItems":256,"uniqueItems":true,"items":dimension},
        "minimum_inside_route_radius_mm":dimension,
        "minimum_board_ligament_mm":dimension,
        "panel_limit":object(json!({"width_mm":dimension,"height_mm":dimension,"allow_rotation":boolean}), &["width_mm","height_mm"]),
        "maximum_drill_hits_per_tool":{"type":"integer","minimum":1},
        "minimum_via_to_smd_clearance_mm":dimension,
        "via_in_pad_allowances":{"type":"object","additionalProperties":{
            "type":"array","minItems":1,"uniqueItems":true,"items":{"type":"string"}}},
        "maximum_mask_expansion_mm":dimension,
        "maximum_mask_contraction_mm":dimension,
        "check_foreign_mask_copper":boolean,
        "maximum_tented_via_drill_mm":dimension,
        "minimum_silk_stroke_mm":dimension,
        "minimum_silk_profile_setback_mm":dimension,
        "report_copper_balance":boolean,
        "copper_density_windows":object(json!({
            "size_mm":{"type":"array","minItems":2,"maxItems":2,"items":dimension},
            "step_mm":{"type":"array","minItems":2,"maxItems":2,"items":dimension}
        }), &["size_mm","step_mm"]),
        "maximum_copper_density_gradient":{"type":"number","minimum":0,"maximum":1},
        "minimum_paste_aperture_width_mm":dimension,
        "minimum_paste_hole_clearance_mm":dimension,
        "maximum_drill_aspect_ratio":{"type":"number","exclusiveMinimum":0}
    });
    dfm_rule_properties
        .as_object_mut()
        .expect("DFM rule schema properties")
        .extend(
            fabrication_rule_properties
                .as_object()
                .expect("fabrication rule schema properties")
                .clone(),
        );
    let layer_land = object(
        json!({"a":point,"b":point,"diameter":dimension,"shape":land}),
        &["a", "b", "diameter"],
    );
    let layer_override = object(
        json!({"layer":name,"land":{"oneOf":[
            object(json!({"mode":{"const":"suppress"}}), &["mode"]),
            object(json!({"mode":{"const":"replace"},"geometry":layer_land}), &["mode","geometry"])
        ]}}),
        &["layer", "land"],
    );
    let pair_end = object(
        json!({"positive":text,"negative":text}),
        &["positive", "negative"],
    );
    let copper_thicknesses = json!({"type":"array","items":object(json!({
        "layer":name,"thickness_mm":dimension,"foil_thickness_mm":dimension
    }), &["layer","thickness_mm"])});
    let reject_loss = json!({"type":"array","uniqueItems":true,
        "items":{"enum":["connectivity","fabrication","display"]}});
    let dielectric_intervals = json!({"type":"array","items":object(json!({
        "id":name,
        "upper":name,"lower":name,"thickness_mm":dimension,
        "guaranteed_min_thickness_mm":dimension,"guaranteed_max_thickness_mm":dimension,
        "material":{"type":"string","minLength":1,"maxLength":128},
        "material_id":name,
        "relative_permittivity":{"type":"number","exclusiveMinimum":1,"maximum":128}
        ,"loss_tangent":{"type":"number","minimum":0,"maximum":0.1}
    }), &["upper","lower","thickness_mm"])});
    let material_measurements = json!({"type":"array","items":object(json!({
        "frequency_hz":{"type":"integer","minimum":1,"maximum":100000000000_i64},
        "relative_permittivity":{"type":"number","exclusiveMinimum":1,"maximum":128},
        "loss_tangent":{"type":"number","minimum":0,"maximum":0.1}
    }), &["frequency_hz","relative_permittivity"])});
    #[rustfmt::skip]
    let edit_shapes = vec![
        edit("outline",json!({"min":point,"max":point}), &["min","max"]),
        edit("set_copper_layers",json!({"inner":{"type":"array","items":name,"uniqueItems":true}}), &["inner"]),
        edit("set_copper_thicknesses",json!({"layers":copper_thicknesses}), &["layers"]),
        edit("set_dielectrics",json!({"intervals":dielectric_intervals}), &["intervals"]),
        edit("set_dielectric_material",json!({"id":name,"name":text,"source":text,"source_revision":text,
            "measurements":material_measurements}), &["id","name","source"]),
        edit("remove_dielectric_material",json!({"id":name}), &["id"]),
        edit("set_reference_planes",json!({"references":{"type":"array","items":object(json!({
            "signal_layer":name,"pour":name,"net":name,"net_class":name,"split_annotation":{"type":"string","minLength":1,"maxLength":512}
        }), &["signal_layer","pour","net"])}}), &["references"]),
        edit("acknowledge_reference",json!({"track_id":name,"pour":name,"reason":{"type":"string","minLength":1,"maxLength":512}}), &["track_id","pour","reason"]),
        edit("set_physical_stackup",json!({
            "inner":{"type":"array","items":name,"uniqueItems":true},"copper":copper_thicknesses,
            "dielectrics":dielectric_intervals,
            "materials":{"type":"object","additionalProperties":object(json!({"name":text,"source":text,"source_revision":text,
                "measurements":material_measurements}), &["name","source"])},
            "fabrication_profile":{"enum":["prototype"]},
            "thickness_mm":{"type":"number","minimum":0.1,"maximum":10},
            "thickness_tolerance_mm":{"type":"number","minimum":0,"maximum":1}
        }), &["inner","copper","dielectrics"]),
        edit("clear_physical_stackup",json!({}), &[]),
        edit("set_board_thickness",json!({"thickness_mm":{"type":"number","minimum":0.1,"maximum":10}}), &["thickness_mm"]),
        edit("dfm_preset",json!({"preset":{"enum":["etchline","jlcpcb_standard","pcbway_standard","oshpark_two_layer"]}}), &["preset"]),
        edit("dfm_rules",json!({"rules":object(dfm_rule_properties, &[])}), &["rules"]),
        board_profile,
        keepout,
        footprint.clone(),
        edit("net_via_tenting",json!({"net":name,
            "tenting":object(json!({"top":boolean,"bottom":boolean}), &["top","bottom"])}),
            &["net","tenting"]),
        edit("set_via_spans",json!({"net":name,
            "spans":{"type":"array","items":object(json!({"from":name,"to":name}), &["from", "to"])}}),
            &["net","spans"]),
        edit("stitch_vias",json!({"id_prefix":name,"net":name,"pitch_mm":dimension,
            "clearance_mm":{"type":"number","minimum":0},
            "edge_setback_mm":{"type":"number","minimum":0},"avoid_keepouts":boolean}),
            &["id_prefix","net","pitch_mm"]),
        edit("via_tenting",json!({"id":name,
            "tenting":object(json!({"top":boolean,"bottom":boolean}), &[])}),
            &["id","tenting"]),
        edit("set_pad_stack", json!({
            "pad":{"type":"string","description":"COMPONENT.PAD"},
            "overrides":{"type":"array","items":layer_override}
        }), &["pad","overrides"]),
        edit("set_paste_exclusions",json!({"pad":text,"exclusions":{"type":"array","maxItems":32,
            "items":object(json!({"offset_mm":point,"diameter_mm":dimension}), &["offset_mm","diameter_mm"])}}), &["pad","exclusions"]),
        edit("set_paste_window_grid",json!({"pad":text,"grid":{"anyOf":[object(json!({
            "rows":{"type":"integer","minimum":1,"maximum":16},"columns":{"type":"integer","minimum":1,"maximum":16},
            "web_mm":dimension}), &["rows","columns","web_mm"]),{"type":"null"}]}}), &["pad","grid"]),
        edit("pad_apertures",json!({"pad":{"type":"string","description":"COMPONENT.PAD"},"settings":settings}), &["pad","settings"]),
        edit("set_assembly_variant_alternate",json!({"variant":name,"component":name,"alternate":{"anyOf":[
            object(json!({"part":part,"library_revision":library_rev}), &["part","library_revision"]),{"type":"null"}]}}),
            &["variant","component","alternate"]),
        edit("set_bottom_placement",json!({"convention":{"anyOf":[object(json!({
            "mirror":{"enum":["x","y","none"]},"clockwise":boolean
        }), &["mirror","clockwise"]),{"type":"null"}]}}), &["convention"]),
        edit("set_assembly_datum",json!({"name":name,"at":point,"x_axis_deg":{"type":"integer","enum":[0,90,180,270],"default":0}}), &["name","at"]),
        edit("select_assembly_datum",json!({"name":{"anyOf":[name,{"type":"null"}]}}), &["name"]),
        edit("set_assembly_variant_value",json!({"variant":name,"component":name,"value":{"anyOf":[text,{"type":"null"}]}}),
            &["variant","component","value"]),
        edit("assembly_variant",json!({"name":name,"populate":{"type":"object","additionalProperties":boolean}}), &["name","populate"]),
        edit("assembly_metadata",json!({"id":name,"metadata":assembly_metadata,
            "clear":{"type":"array","items":assembly_metadata_field,"uniqueItems":true}}), &["id","metadata"]),
        edit("record_substitution_decision",json!({"id":name,"original":key,"selected":key,
            "reason":{"type":"string","minLength":1,"maxLength":512},
            "sources":{"type":"array","minItems":1,"maxItems":32,
                "items":object(json!({"document":{"type":"string","minLength":1,"maxLength":1000},"revision":{"type":"string","maxLength":100}}), &["document"])}}),
            &["id","original","selected","reason","sources"]),
        edit("upgrade_parts",json!({"upgrades":{"type":"array","minItems":1,"maxItems":512,
            "items":object(json!({"reference":name,"from":key,"target":key,"catalog":catalog,
                "pin_map":{"type":"array","items":object(json!({"from":name,"to":{"anyOf":[name,{"type":"null"}]}}),&["from","to"])} }),
                &["reference","from","target"])}}), &["upgrades"]),
        edit("upgrade_part",json!({"reference":name,"from":key,"target":key,"catalog":catalog,
            "pin_map":{"type":"array","items":object(json!({"from":name,"to":{"anyOf":[name,{"type":"null"}]}}),&["from","to"])} }),
            &["reference","from","target"]),
        edit("use_part",json!({"part":qualified,"library_revision":library_rev,"catalog":catalog}),
            &["part","library_revision"]),
        edit("place",json!({"id":name,"part":part,"library_revision":library_rev,
            "at":point,"rotation":component_rotation,"side":side}),
            &["id","part","library_revision","at","rotation","side"]),
        edit("add_component",json!({"id":name,"part":part,"library_revision":library_rev}), &["id","part","library_revision"]),
        edit("place_component",json!({"id":name,"at":point,"rotation":component_rotation,"side":side}), &["id","at","rotation","side"]),
        edit("flip_placement_group",json!({"id":name,"pivot_x_mm":{"type":"number"}}), &["id","pivot_x_mm"]),
        edit("rotate_placement_group",json!({"id":name,"pivot":point,"rotation":component_rotation}), &["id","pivot","rotation"]),
        edit("translate_placement_group",json!({"id":name,"delta":point}), &["id","delta"]),
        edit("distribute_courtyards",json!({"members":{"type":"array","minItems":3,"maxItems":128,
            "uniqueItems":true,"items":name},"axis":{"enum":["x","y"]}}), &["members","axis"]),
        edit("align_courtyard_edge",json!({"members":{"type":"array","minItems":2,"maxItems":128,"uniqueItems":true,"items":name},
            "anchor":name,"edge":{"enum":["left","right","top","bottom"]}}), &["members","anchor","edge"]),
        edit("set_decoupling_proximity",json!({"id":name,"supply_pad":text,"capacitor_pad":text,"target_mm":dimension}),
            &["id","supply_pad","capacitor_pad","target_mm"]),
        edit("set_placement_corridor",json!({"id":name,"net":name,"min":point,"max":point,
            "allow":{"type":"array","uniqueItems":true,"items":name}}), &["id","net","min","max","allow"]),
        {
            let mut schema = edit("set_placement_pad_distance",json!({"id":name,"pads":{"type":"array","minItems":2,"maxItems":2,"items":text},
                "maximum_mm":dimension,"maximum":object(json!({"unit":unit,"value":{"type":"number","exclusiveMinimum":0}}), &["unit","value"])
            }), &["id","pads"]);
            schema["oneOf"] = json!([{"required":["maximum_mm"]},{"required":["maximum"]}]);
            schema
        },
        edit("set_connector_placement",json!({"component":name,"segment":{"type":"integer","minimum":0},
            "facing":{"enum":["top","bottom","left","right"]},"maximum_setback_mm":{"type":"number","minimum":0},
            "maximum_overhang_mm":{"type":"number","minimum":0}}),
            &["component","segment","facing","maximum_setback_mm","maximum_overhang_mm"]),
        edit("seed_template_placement",json!({"source":text,"target":text,"delta":point}), &["source","target","delta"]),
        edit("apply_placement_trial",json!({"source_revision":revision,"options":object(json!({
            "group":name,"step_mm":dimension,"radius_steps":{"type":"integer","minimum":1,"maximum":4}
        }), &["group","step_mm","radius_steps"]),"delta_um":point,"plan_id":text}), &["source_revision","options","delta_um","plan_id"]),
        edit("set_placement_group",json!({"id":name,"members":{"type":"array","uniqueItems":true,
            "maxItems":128,"items":name}}), &["id","members"]),
        {
            let length = object(json!({"unit":{"enum":["mm","mil"]},"value":{"type":"number","exclusiveMinimum":0}}), &["unit","value"]);
            edit("space_footprints",json!({"reference":name,"target":name,"axis":{"enum":["x","y"]},
                "gap":length,"tolerance":length,"locked_reference":boolean}), &["reference","target","axis","gap","tolerance"])
        },
        edit("disposition_layout_clearance",json!({"component":name,"edge":text,"reviewer_note":text}), &["component","edge","reviewer_note"]),
        edit("move_component",movement.clone(), &["id","at","rotation","side"]),
        edit("set_component_lock",json!({"id":name,"locked":boolean}), &["id","locked"]),
        edit("connect",json!({"net":net_name,"pads":pads}), &["net","pads"]),
        edit("disconnect",json!({"net":net_name,"pads":pads}), &["net","pads"]),
        edit("connect_pins",json!({"net":net_name,"pins":pins}), &["net","pins"]),
        edit("disconnect_pins",json!({"net":net_name,"pins":pins}), &["net","pins"]),
        edit("clear_route",json!({"net":net_name}), &["net"]),
        edit("lock_copper",json!({"objects":copper_ids}), &["objects"]),
        edit("unlock_copper",json!({"objects":copper_ids}), &["objects"]),
        edit("delete_copper",json!({"id":copper_ids["items"]}), &["id"]),
        edit("net_class",json!({"name":name,"revision":library_rev,"trace_width":dimension,
            "clearance":dimension,"via_land":dimension,"via_drill":dimension,
            "trace_profile":object(json!({"revision":library_rev,"layer":name,"trace_width_mm":dimension,"tolerance_mm":dimension,
                "permissible_layers":{"type":"array","uniqueItems":true,"items":name},"expected_return_net":name}), &["revision","layer","trace_width_mm"]),
            "requested_impedance_ohm":{"type":"number","minimum":1,"maximum":1000,"multipleOf":0.001,
                "description":"A stored design target in ohms. It is not a measured board property."}}),
            &["name","revision","trace_width","clearance","via_land","via_drill"]),
        edit("trace_profile_escape",json!({"id":name,"track":name,"reason":{"type":"string","minLength":3,"maxLength":500},
            "revision":revision,"expires_revision":revision}), &["id","track","reason","revision"]),
        edit("rule_region",json!({"id":name,"polygon":{"type":"array","minItems":3,"items":point},
            "layers":{"type":"array","items":name,"uniqueItems":true},"net_class":name,"net":name,
            "precedence":{"type":"integer","default":0},"clearance_mm":dimension,
            "minimum_via_diameter_mm":dimension,"minimum_via_drill_mm":dimension,
            "minimum_trace_width_mm":dimension,"forbid_via_capture":boolean,"adjacent_vias_only":boolean}),
            &["id","polygon"]),
        edit("set_net_clearance",json!({"net":net_name,"clearance_mm":{"oneOf":[dimension,{"type":"null"}]}}), &["net","clearance_mm"]),
        edit("assign_net_class",json!({"net":net_name,"class":name}), &["net","class"]),
        edit("differential_pair",json!({"id":name,
            "nets":json!({"type":"array","minItems":2,"maxItems":2,"items":name,
                "description":"Two distinct known nets"}),
            "spacing_mm":dimension,"width_mm":dimension,
            "member_widths_mm":{"type":"array","minItems":2,"maxItems":2,"items":dimension,
                "description":"Optional positive widths for nets[0] and nets[1], independently; omitted members use width_mm."},
            "member_clearances_mm":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0},
                "description":"Optional minimum clearance for nets[0] and nets[1], independently; omitted values add no member-specific minimum."},
            "max_length_mm":dimension,
            "max_skew_mm":json!({"type":"number","minimum":0}),
            "terminals":object(json!({"start":pair_end,"goal":pair_end}), &["start","goal"]),
            "max_breakout_mm":{"type":"number","minimum":0,"default":0.5}}),
            &["id","nets","spacing_mm","width_mm"]),
        edit("apply_pair_tuning",json!({
            "pair":name,"track":name,"mate":name,
            "normal_steps_um":{"type":"integer","minimum":1,"maximum":crate::model::LIMIT},
            "expected_path_um":{"type":"array","minItems":4,"maxItems":4,"items":{
                "type":"array","minItems":2,"maxItems":2,"items":{"type":"integer"}
            }}
        }), &["pair","track","mate","normal_steps_um","expected_path_um"]),
        edit("delete_differential_pair",json!({"id":name}), &["id"]),
        copper_pour,
        edit("delete_copper_pour",json!({"id":name}), &[]),
        edit("set_pour_priorities", json!({
            "priorities":{"type":"array","minItems":1,"items":object(
                json!({"id":name,"priority":{"type":"integer"}}), &["id","priority"]
            )}
        }), &["priorities"]),
        edit("generate_schematic",json!({}), &[]),
        edit("relayout_schematic",json!({}), &[]),
        edit("set_sparse_bus_members",json!({
            "id":name,"members":{"type":"object","propertyNames":{"pattern":"^(0|[1-9][0-9]{0,4})$"},"additionalProperties":name}
        }), &["id","members"]),
        edit("define_bus_concatenation",json!({
            "id":name,"sources":{"type":"array","minItems":1,"maxItems":4096,"items":name}
        }), &["id","sources"]),
        edit("define_bus_slice_connection",json!({
            "id":name,"slice":{"type":"object","additionalProperties":false,
                "required":["source","first","last","destinations"],"properties":{
                    "source":name,"first":{"type":"integer","minimum":0,"maximum":65535},
                    "last":{"type":"integer","minimum":0,"maximum":65535},
                    "destinations":{"type":"array","minItems":1,"maxItems":4096,"items":name}
                }}
        }), &["id","slice"]),
        edit("define_bus_bit_alias",json!({
            "id":name,"target":{"type":"object","additionalProperties":false,
                "required":["range","index"],"properties":{
                    "range":name,"index":{"type":"integer","minimum":0,"maximum":65535}
                }}
        }), &["id","target"]),
        edit("set_configuration_pin",json!({
            "device":name,"pin":name,"reservation":{"type":"object","additionalProperties":false,
                "required":["reserved_for","requested_use"],"properties":{
                    "reserved_for":name,"requested_use":{"enum":["configuration","gpio"]}
                }}
        }), &["device","pin","reservation"]),
        edit("set_pin_package_migration",json!({
            "device":name,"id":name,"migration":{"type":"object","additionalProperties":false,
                "required":["source","target","balls"],"properties":{
                    "source":{"type":"object","required":["part","library_revision"],
                        "properties":{"part":name,"library_revision":{"type":"integer","minimum":1}}},
                    "target":{"type":"object","required":["part","library_revision"],
                        "properties":{"part":name,"library_revision":{"type":"integer","minimum":1}}},
                    "balls":{"type":"object","minProperties":1,"propertyNames":name,"additionalProperties":name}
                }}
        }), &["device","id","migration"]),
        edit("set_planned_pin_pair",json!({
            "device":name,"id":name,"pair":{"type":"object","additionalProperties":false,
                "required":["positive","negative"],"properties":{"positive":name,"negative":name}}
        }), &["device","id","pair"]),
        edit("set_pin_clock_input",json!({
            "device":name,"pin":name,"input":{"type":"object","additionalProperties":false,
                "required":["clock_capable","requested_signal"],"properties":{
                    "clock_capable":{"type":"boolean"},"requested_signal":{"enum":["clock","data"]}
                }}
        }), &["device","pin","input"]),
        edit("set_pin_bank_voltage",json!({
            "device":name,"bank":name,"voltage":{"type":"object","additionalProperties":false,
                "required":["supply_mv","requests_mv"],"properties":{
                    "supply_mv":{"type":"integer","minimum":1,"maximum":65535},
                    "requests_mv":{"type":"object","propertyNames":name,"additionalProperties":{
                        "type":"integer","minimum":1,"maximum":65535
                    }}
                }}
        }), &["device","bank","voltage"]),
        edit("set_firmware_map_comparison",json!({
            "id":name,"comparison":{"type":"object","additionalProperties":false,
                "required":["map_id","from_revision","to_revision"],"properties":{
                    "map_id":name,"from_revision":revision,"to_revision":revision
                }}
        }), &["id","comparison"]),
        edit("set_firmware_mux_table",json!({
            "id":name,"table":{"type":"object","additionalProperties":false,
                "required":["device","functions"],"properties":{
                    "device":name,"functions":{"type":"object","propertyNames":name,"additionalProperties":name}
                }}
        }), &["id","table"]),
        edit("set_firmware_startup_mode",json!({
            "map_id":name,"signal":name,"mode":{"enum":["high_impedance","drive_low","drive_high"]}
        }), &["map_id","signal","mode"]),
        edit("set_firmware_signal_polarity",json!({
            "map_id":name,"signal":name,"polarity":{"enum":["active_low","active_high"]}
        }), &["map_id","signal","polarity"]),
        edit("set_firmware_gpio_map",json!({
            "id":name,"map":{"type":"object","additionalProperties":false,
                "required":["device","signals"],"properties":{
                    "device":name,"signals":{"type":"object","propertyNames":name,"additionalProperties":name}
                }}
        }), &["id","map"]),
        edit("set_brownout_case",json!({
            "sequence_id":name,"id":name,"case":{"type":"object","additionalProperties":false,
                "required":["reset","dip_us","recovery_us"],"properties":{
                    "reset":name,"dip_us":{"type":"integer","minimum":1},
                    "recovery_us":{"type":"integer","minimum":0}
                }}
        }), &["sequence_id","id","case"]),
        edit("set_rail_shutdown_constraint",json!({
            "sequence_id":name,"rail":name,"constraint":{"type":"object","additionalProperties":false,
                "required":["after","reason"],"properties":{
                    "after":{"type":"array","minItems":1,"uniqueItems":true,"items":name},
                    "reason":{"type":"string","minLength":1}
                }}
        }), &["sequence_id","rail","constraint"]),
        edit("set_reset_release",json!({
            "sequence_id":name,"reset":name,"release":{"type":"object","additionalProperties":false,
                "required":["rail","release_us"],"properties":{
                    "rail":name,"release_us":{"type":"integer","minimum":0}
                }}
        }), &["sequence_id","reset","release"]),
        edit("set_rail_settling_intervals",json!({
            "id":name,"settling_us":{"type":"object","propertyNames":name,
                "additionalProperties":{"type":"integer","minimum":0}}
        }), &["id","settling_us"]),
        edit("set_rail_enable_dependencies",json!({
            "id":name,"enable_dependencies":{"type":"object","minProperties":1,"propertyNames":name,
                "additionalProperties":{"type":"array","items":name,"uniqueItems":true}}
        }), &["id","enable_dependencies"]),
        edit("set_power_supply_limit",json!({
            "budget_id":name,"id":name,"supply":{"type":"object","additionalProperties":false,
                "required":["group_id","limit_ua"],"properties":{
                    "group_id":name,"limit_ua":{"type":"integer","minimum":1}
                }}
        }), &["budget_id","id","supply"]),
        edit("set_power_load_group",json!({
            "budget_id":name,"id":name,"group":{"type":"object","additionalProperties":false,
                "required":["simultaneous_modes","exclusive_modes"],"properties":{
                    "simultaneous_modes":{"type":"array","items":name,"uniqueItems":true},
                    "exclusive_modes":{"type":"array","items":name,"uniqueItems":true}
                }}
        }), &["budget_id","id","group"]),
        edit("set_power_converter_stage",json!({
            "budget_id":name,"id":name,"stage":{"type":"object","additionalProperties":false,
                "required":["mode_id","output_mv","efficiency_ppm"],"properties":{
                    "mode_id":name,"output_mv":{"type":"integer","minimum":1,"maximum":4294967295u64},
                    "efficiency_ppm":{"type":"integer","minimum":1,"maximum":1000000}
                }}
        }), &["budget_id","id","stage"]),
        edit("set_power_duty_profile",json!({
            "budget_id":name,"id":name,"profile":{"type":"object","additionalProperties":false,
                "required":["mode_ppm"],"properties":{"mode_ppm":{
                    "type":"object","propertyNames":name,"additionalProperties":{
                        "type":"integer","minimum":0,"maximum":1000000
                    }
                }}}
        }), &["budget_id","id","profile"]),
        edit("set_power_operating_mode",json!({
            "budget_id":name,"mode_id":name,"mode":{"type":"object","additionalProperties":false,
                "required":["currents_ua"],"properties":{"currents_ua":{
                    "type":"object","propertyNames":name,"additionalProperties":{"type":"integer","minimum":0}
                }}}
        }), &["budget_id","mode_id","mode"]),
        edit("set_battery_runtime_scenario",json!({
            "battery_id":name,"id":name,"scenario":{"type":"object","additionalProperties":false,
                "required":["baseline_idle_ua","comparison_idle_ua"],"properties":{
                    "baseline_idle_ua":{"type":"integer","minimum":1},
                    "comparison_idle_ua":{"type":"integer","minimum":1},
                    "reserve_id":name
                }}
        }), &["battery_id","id","scenario"]),
        edit("set_battery_reserve",json!({
            "battery_id":name,"id":name,"reserve_ppm":{"type":"integer","minimum":0,"maximum":1000000}
        }), &["battery_id","id","reserve_ppm"]),
        edit("set_battery_mission",json!({
            "battery_id":name,"id":name,"mission":{"type":"object","additionalProperties":false,
                "required":["phases"],"properties":{"phases":{"type":"array","minItems":1,"items":{
                    "type":"object","additionalProperties":false,"required":["id","duration_ms","current_ua"],
                    "properties":{"id":name,"duration_ms":{"type":"integer","minimum":1},
                        "current_ua":{"type":"integer","minimum":0}}
                }}}}
        }), &["battery_id","id","mission"]),
        edit("set_battery_standby_load",json!({
            "battery_id":name,"id":name,"load":{"type":"object","additionalProperties":false,
                "required":["enabled","enabled_input_ua","disabled_quiescent_ua"],"properties":{
                    "enabled":{"type":"boolean"},"enabled_input_ua":{"type":"integer","minimum":0},
                    "disabled_quiescent_ua":{"type":"integer","minimum":0}
                }}
        }), &["battery_id","id","load"]),
        edit("set_battery_capacity",json!({
            "id":name,"capacity":{"type":"object","additionalProperties":false,
                "required":["nominal_capacity_uah","nominal_voltage_mv","derating_ppm"],"properties":{
                    "nominal_capacity_uah":{"type":"integer","minimum":1},
                    "nominal_voltage_mv":{"type":"integer","minimum":1,"maximum":4294967295u64},
                    "derating_ppm":{"type":"integer","minimum":0,"maximum":1000000}
                }}
        }), &["id","capacity"]),
        edit("set_dc_current_balance_check",json!({
            "network_id":name,"id":name,"check":{"type":"object","additionalProperties":false,
                "required":["study_id","source_node","expected_ua","tolerance_ua"],"properties":{
                    "study_id":name,"source_node":name,"expected_ua":{"type":"integer"},
                    "tolerance_ua":{"type":"integer","minimum":0}
                }}
        }), &["network_id","id","check"]),
        edit("set_dc_voltage_limit",json!({
            "network_id":name,"id":name,"limit":{"type":"object","additionalProperties":false,
                "required":["study_id","node","minimum_uv"],"properties":{
                    "study_id":name,"node":name,"minimum_uv":{"type":"integer"}
                }}
        }), &["network_id","id","limit"]),
        edit("set_dc_source_sharing",json!({
            "network_id":name,"id":name,"sharing":{"type":"object","additionalProperties":false,
                "required":["study_id","source_node","branches","tolerance_ua"],"properties":{
                    "study_id":name,"source_node":name,
                    "branches":{"type":"array","minItems":2,"uniqueItems":true,"items":name},
                    "tolerance_ua":{"type":"integer","minimum":0}
                }}
        }), &["network_id","id","sharing"]),
        edit("set_dc_fixed_current_study",json!({
            "network_id":name,"id":name,"study":{"type":"object","additionalProperties":false,
                "required":["selection_id","sinks_ua"],"properties":{
                    "selection_id":name,"sinks_ua":{"type":"object","propertyNames":name,
                        "additionalProperties":{"type":"integer","minimum":0}}
                }}
        }), &["network_id","id","study"]),
        edit("set_dc_reference_selection",json!({
            "network_id":name,"id":name,"selection":{"type":"object","additionalProperties":false,
                "required":["study_id","reference_nodes"],"properties":{
                    "study_id":name,"reference_nodes":{"type":"array","items":name,"uniqueItems":true}
                }}
        }), &["network_id","id","selection"]),
        edit("set_dc_island_study",json!({
            "network_id":name,"id":name,"study":{"type":"object","additionalProperties":false,
                "required":["source_potentials_uv"],"properties":{"source_potentials_uv":{
                    "type":"object","propertyNames":name,"additionalProperties":{"type":"integer"}
                }}}
        }), &["network_id","id","study"]),
        edit("set_dc_temperature_model",json!({
            "network_id":name,"id":name,"model":{"type":"object","additionalProperties":false,
                "required":["branch_id","coefficient_ppm_per_c","reference_millic","temperature_millic"],
                "properties":{"branch_id":name,"coefficient_ppm_per_c":{"type":"integer"},
                    "reference_millic":{"type":"integer"},"temperature_millic":{"type":"integer"}}
            }
        }), &["network_id","id","model"]),
        edit("set_dc_contact_resistance",json!({
            "network_id":name,"id":name,"contact":{"type":"object","additionalProperties":false,
                "required":["branch_id","resistance_nano_ohms"],"properties":{
                    "branch_id":name,"resistance_nano_ohms":{"type":"integer","minimum":1}
                }}
        }), &["network_id","id","contact"]),
        edit("set_dc_parallel_group",json!({
            "network_id":name,"id":name,"group":{"type":"object","additionalProperties":false,
                "required":["branches"],"properties":{"branches":{
                    "type":"array","minItems":2,"items":name,"uniqueItems":true
                }}}
        }), &["network_id","id","group"]),
        edit("set_dc_copper_branch",json!({
            "network_id":name,"id":name,"branch":{"type":"object","additionalProperties":false,
                "required":["from","to","length_um","width_um","thickness_um","resistivity_nano_ohm_m"],
                "properties":{"from":name,"to":name,
                    "length_um":{"type":"integer","minimum":1,"maximum":4294967295u64},"width_um":{"type":"integer","minimum":1,"maximum":4294967295u64},"thickness_um":{"type":"integer","minimum":1,"maximum":4294967295u64},
                    "resistivity_nano_ohm_m":{"type":"integer","minimum":1,"maximum":4294967295u64}}}
        }), &["network_id","id","branch"]),
        edit("set_thermal_temperature_margin",json!({
            "id":name,"margin":{"type":"object","additionalProperties":false,
                "required":["scenario_id"],"properties":{
                    "scenario_id":name,"maximum_millic":{"type":["integer","null"]}
                }}
        }), &["id","margin"]),
        edit("set_thermal_shared_heatsink",json!({
            "id":name,"heatsink":{"type":"object","additionalProperties":false,
                "required":["loss_ids","ambient_millic","sink_to_ambient_mk_per_w"],"properties":{
                    "loss_ids":{"type":"array","minItems":1,"uniqueItems":true,"items":name},
                    "ambient_millic":{"type":"integer"},
                    "sink_to_ambient_mk_per_w":{"type":"integer","minimum":0,"maximum":4294967295u64}
                }}
        }), &["id","heatsink"]),
        edit("set_thermal_resistance_chain",json!({
            "id":name,"chain":{"type":"object","additionalProperties":false,
                "required":["segments"],"properties":{"segments":{"type":"array","minItems":1,"items":{
                    "type":"object","additionalProperties":false,"required":["id","resistance_mk_per_w"],
                    "properties":{"id":name,"resistance_mk_per_w":{"type":"integer","minimum":0,"maximum":4294967295u64}}
                }}}}
        }), &["id","chain"]),
        edit("set_thermal_ambient_scenario",json!({
            "id":name,"scenario":{"type":"object","additionalProperties":false,
                "required":["loss_id","ambient_millic","junction_to_ambient_mk_per_w"],"properties":{
                    "loss_id":name,"ambient_millic":{"type":"integer"},
                    "junction_to_ambient_mk_per_w":{"type":"integer","minimum":0,"maximum":4294967295u64}
                }}
        }), &["id","scenario"]),
        edit("set_thermal_component_loss",json!({
            "id":name,"loss":{"type":"object","additionalProperties":false,
                "required":["component","input_uw","output_uw"],"properties":{
                    "component":name,"input_uw":{"type":"integer","minimum":0},
                    "output_uw":{"type":"integer","minimum":0}
                }}
        }), &["id","loss"]),
        edit("cancel_experiment_run",json!({
            "id":name,"reason":{"type":"string","minLength":1}
        }), &["id","reason"]),
        edit("set_boundary_scan_output_states",json!({
            "id":name,"states":{"type":"object","additionalProperties":false,
                "required":["chain_id","by_pad"],"properties":{
                    "chain_id":name,"by_pad":{"type":"object","minProperties":1,"maxProperties":1024,
                        "additionalProperties":{"enum":["high","low","uncontrolled"]}}
                }
            }
        }), &["id","states"]),
        edit("set_functional_cleanup_steps",json!({
            "id":name,"cleanup":{"type":"object","additionalProperties":false,
                "required":["run_status","supplies"],"properties":{
                    "run_status":{"enum":["completed","aborted"]},
                    "supplies":{"type":"object","minProperties":1,"maxProperties":32,
                        "additionalProperties":{"enum":["shutdown","discharge"]}}
                }
            }
        }), &["id","cleanup"]),
        edit("set_functional_retry_rule",json!({
            "id":name,"rule":{"type":"object","additionalProperties":false,
                "required":["attempts"],"properties":{
                    "attempts":{"type":"array","minItems":1,"maxItems":8,"items":{
                        "type":"object","additionalProperties":false,"required":["outcome","detail"],
                        "properties":{"outcome":{"enum":["failed","passed"]},
                            "detail":{"type":"string","minLength":1,"maxLength":128}}
                    }}
                }
            }
        }), &["id","rule"]),
        edit("set_functional_measurement_window",json!({
            "id":name,"window":{"type":"object","additionalProperties":false,
                "required":["channel","minimum_mv","maximum_mv","reading_mv"],"properties":{
                    "channel":name,
                    "minimum_mv":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                    "maximum_mv":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                    "reading_mv":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                }
            }
        }), &["id","window"]),
        edit("set_functional_stimulus_limit",json!({
            "id":name,"limits":{"type":"object","additionalProperties":false,
                "required":["pad","maximum_mv","requested_mv"],"properties":{
                    "pad":{"type":"string","minLength":1},
                    "maximum_mv":{"type":"integer","minimum":1,"maximum":100000},
                    "requested_mv":{"type":"integer","minimum":1,"maximum":100000},
                }
            }
        }), &["id","limits"]),
        edit("set_changeover_count",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["line","first_job","second_job","first_feeders","second_feeders"],
                "properties":{
                    "line":name,"first_job":name,"second_job":name,
                    "first_feeders":{"type":"array","minItems":1,"maxItems":32,"items":name},
                    "second_feeders":{"type":"array","minItems":1,"maxItems":32,"items":name}
                }
            }
        }), &["id","record"]),
        edit("set_tray_pocket_index",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["tray","requested_index","skipped_index"],"properties":{
                    "tray":name,
                    "requested_index":{"type":"integer","minimum":1,"maximum":1000},
                    "skipped_index":{"type":"integer","minimum":1,"maximum":1000}
                }
            }
        }), &["id","record"]),
        edit("set_reel_orientation_offset",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["reel","base_angle_degrees","quarter_turns"],"properties":{
                    "reel":name,
                    "base_angle_degrees":{"type":"integer","minimum":0,"maximum":359},
                    "quarter_turns":{"type":"integer","minimum":0,"maximum":3}
                }
            }
        }), &["id","record"]),
        edit("set_nozzle_compatibility",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["package","nozzle","package_size_mm","nozzle_capacity_mm"],
                "properties":{
                    "package":name,"nozzle":name,
                    "package_size_mm":{"type":"integer","minimum":1,"maximum":1000},
                    "nozzle_capacity_mm":{"type":"integer","minimum":1,"maximum":1000}
                }
            }
        }), &["id","record"]),
        edit("set_attrition_allowance",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["item","base_units","allowance_per_mille"],
                "properties":{
                    "item":name,
                    "base_units":{"type":"integer","minimum":1,"maximum":1000000},
                    "allowance_per_mille":{"type":"integer","minimum":0,"maximum":1000}
                }
            }
        }), &["id","record"]),
        edit("set_minimum_order_multiple",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["item","required_units","pack_size"],
                "properties":{
                    "item":name,
                    "required_units":{"type":"integer","minimum":1,"maximum":1000000},
                    "pack_size":{"type":"integer","minimum":1,"maximum":1000000}
                }
            }
        }), &["id","record"]),
        edit("set_split_order_costing",json!({
            "id":name,"costing":{"type":"object","additionalProperties":false,
                "required":["allocations","assumptions"],"properties":{
                    "allocations":{"type":"array","minItems":1,"items":{"type":"object","additionalProperties":false,
                        "required":["supplier_id","quantity","unit_minor","fixed_fee_minor"],"properties":{
                            "supplier_id":{"type":"string"},"quantity":{"type":"integer","minimum":1,"maximum":4294967295_u64},
                            "unit_minor":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                            "fixed_fee_minor":{"type":"integer","minimum":0,"maximum":4294967295_u64}}}},
                    "assumptions":{"type":"object","additionalProperties":false,
                        "required":["fee_applies_once_per_supplier","lead_time_scope"],"properties":{
                            "fee_applies_once_per_supplier":{"type":"boolean"},"lead_time_scope":{"type":"string","enum":["excluded"]}}}
                }
            }
        }), &["id","costing"]),
        edit("set_service_procedure",json!({
            "id":name,"procedure":{"type":"object","additionalProperties":false,
                "required":["required_tools","steps"],"properties":{
                    "required_tools":{"type":"array","minItems":1,"uniqueItems":true,"items":name},
                    "steps":{"type":"array","minItems":1,"items":{"type":"string","minLength":1}}
                }
            }
        }), & ["id","procedure"]),
        edit("set_service_kit",json!({
            "id":name,"kit":{"type":"object","additionalProperties":false,
                "required":["owner_id","contents","storage_location"],"properties":{
                    "owner_id":name,
                    "contents":{"type":"object","minProperties":1,"additionalProperties":{"type":"integer","minimum":1,"maximum":4294967295_u64}},
                    "storage_location":{"type":"string","minLength":1}
                }
            }
        }), & ["id","kit"]),
        edit("set_failure_root_cause",json!({
            "id":name,"root_cause":{"type":"object","additionalProperties":false,
                "required":["incident_ids","cause","evidence","owner_id"],"properties":{
                    "incident_ids":{"type":"array","minItems":1,"uniqueItems":true,"items":name},
                    "cause":{"type":"string","minLength":1,"maxLength":512},
                    "evidence":{"type":"string","minLength":1,"maxLength":1024},
                    "owner_id":name
                }
            }
        }), &["id","root_cause"]),
        edit("set_reliability_observations",json!({
            "id":name,"observations":{"type":"object","additionalProperties":false,
                "required":["cohort_id","evaluation_hour","units"],"properties":{
                    "cohort_id":name,"evaluation_hour":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                    "units":{"type":"object","minProperties":1,"maxProperties":1024,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["entry_hour","end_hour","outcome"],"properties":{
                                "entry_hour":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                                "end_hour":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                                "outcome":{"enum":["failed","withdrawn","survived"]}
                            }}}
                }
            }
        }), &["id","observations"]),
        edit("set_reliability_rate_denominator",json!({
            "id":name,"denominator":{"type":"object","additionalProperties":false,
                "required":["cohort_id","owner","unit_hours","failures"],"properties":{
                    "cohort_id":name,"owner":name,"unit_hours":{"type":"integer","minimum":1},"failures":{"type":"integer","minimum":0}
                }
            }
        }), & ["id","denominator"]),
        edit("set_reliability_cycle_exposure",json!({
            "id":name,"exposure":{"type":"object","additionalProperties":false,
                "required":["cohort_id","unit_id","cycles"],"properties":{
                    "cohort_id":name,"unit_id":name,
                    "cycles":{"type":"object","minProperties":1,"maxProperties":1024,
                        "additionalProperties":{"enum":["completed","interrupted"]}}
                }
            }
        }), &["id","exposure"]),
        edit("set_saved_reference_query",json!({
            "id":name,"query":{"type":"object","additionalProperties":false,
                "required":["index_id","project_id"],"properties":{
                    "index_id":name,"project_id":name,"board_id":{"anyOf":[name,{"type":"null"}]}
                }
            }
        }), &["id","query"]),
        edit("set_search_connectivity",json!({
            "id":name,"query":{"type":"object","additionalProperties":false,
                "required":["rails"],"properties":{
                    "rails":{"type":"array","minItems":2,"maxItems":2,"uniqueItems":true,"items":name}
                }
            }
        }), &["id","query"]),
        edit("set_attachment_redaction",json!({
            "id":name,"redaction":{"type":"object","additionalProperties":false,
                "required":["owner","public_label","private_model_path"],"properties":{
                    "owner":name,"public_label":name,
                    "private_model_path":{"type":"string","minLength":1,"maxLength":512}
                }
            }
        }), &["id","redaction"]),
        edit("set_returned_review_comment",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["map_id","owner_id","alias","comment"],"properties":{
                    "map_id":name,"owner_id":name,"alias":name,
                    "comment":{"type":"string","minLength":1,"maxLength":2000}
                }
            }
        }), &["id","record"]),
        edit("set_disclosure_audit",json!({
            "id":name,"audit":{"type":"object","additionalProperties":false,
                "required":["profile_id","observed_members"],"properties":{
                    "profile_id":name,"observed_members":{"type":"array","maxItems":1000,
                        "items":{"type":"string","minLength":1,"maxLength":512}}
                }
            }
        }), &["id","audit"]),
        edit("set_controller_change_rehearsal",json!({
            "id":name,"controller_changes":{"type":"object","additionalProperties":false,
                "required":["owner_id","firmware_map_id","fixture_map_id","signals","fixture_pins"],"properties":{"owner_id":name,"firmware_map_id":name,"fixture_map_id":name,
        "signals":{"type":"array","minItems":2,"maxItems":2,"items":name},
        "fixture_pins":{"type":"array","minItems":2,"maxItems":2,"items":name}}
            }
        }), &["id","controller_changes"]),
        edit("set_power_redesign_rehearsal",json!({
            "id":name,"power_redesigns":{"type":"object","additionalProperties":false,
                "required":["owner_id","battery_id","regulator_id","load_mw","efficiency_ppm"],"properties":{"owner_id":name,"battery_id":name,"regulator_id":name,
        "load_mw":{"type":"integer","minimum":1},
        "efficiency_ppm":{"type":"integer","minimum":1,"maximum":1000000}}
            }
        }), &["id","power_redesigns"]),
        edit("set_flex_assembly_rehearsal",json!({
            "id":name,"flex_assemblies":{"type":"object","additionalProperties":false,
                "required":["owner_id","sequence_id","fixture_envelope_id"],"properties":{"owner_id":name,"sequence_id":name,"fixture_envelope_id":name}
            }
        }), &["id","flex_assemblies"]),
        edit("set_pilot_lot_rehearsal",json!({
            "id":name,"pilot_lots":{"type":"object","additionalProperties":false,
                "required":["owner_id","quarantine_id","genealogy_ids"],"properties":{"owner_id":name,"quarantine_id":name,"genealogy_ids":{"type":"array","minItems":1,"uniqueItems":true,"items":name}}
            }
        }), &["id","pilot_lots"]),
        edit("set_field_recall_rehearsal",json!({
            "id":name,"field_recalls":{"type":"object","additionalProperties":false,
                "required":["owner_id","scope_id","returned_unit","corrective_change_id"],"properties":{"owner_id":name,"scope_id":name,"returned_unit":name,"corrective_change_id":name}
            }
        }), &["id","field_recalls"]),
        edit("set_historical_replay",json!({
            "id":name,"historical_replays":{"type":"object","additionalProperties":false,
                "required":["owner_id","source_id","expected_format","expected_revision"],"properties":{"owner_id":name,"source_id":name,"expected_format":{"type":"integer","minimum":1},"expected_revision":{"type":"integer","minimum":0}}
            }
        }), &["id","historical_replays"]),
        edit("set_native_run",json!({
            "id":name,"native_runs":{"type":"object","additionalProperties":false,
                "required":["source_id","logs"],"properties":{"source_id":name,"logs":{"type":"object","additionalProperties":{"type":"string","minLength":1}}}
            }
        }), &["id","native_runs"]),
        edit("set_solver_comparison",json!({
            "id":name,"solver_comparisons":{"type":"object","additionalProperties":false,
                "required":["owner_id","solver_id","supply_uv","top_milliohms","bottom_milliohms","observed_uv","tolerance_uv"],"properties":{"owner_id":name,"solver_id":name,
        "supply_uv":{"type":"integer","minimum":1},"top_milliohms":{"type":"integer","minimum":1},
        "bottom_milliohms":{"type":"integer","minimum":1},"observed_uv":{"type":"integer","minimum":0},
        "tolerance_uv":{"type":"integer","minimum":0}}
            }
        }), &["id","solver_comparisons"]),
        edit("set_factory_handoff",json!({
            "id":name,"factory_handoffs":{"type":"object","additionalProperties":false,
                "required":["owner_id","required_files"],"properties":{"owner_id":name,"required_files":{"type":"object","minProperties":1,"additionalProperties":{"type":"integer","minimum":0}}}
            }
        }), &["id","factory_handoffs"]),
        edit("set_review_pseudonyms",json!({
            "id":name,"map":{"type":"object","additionalProperties":false,
                "required":["profile_id","aliases"],"properties":{
                    "profile_id":name,"aliases":{"type":"object","minProperties":1,"maxProperties":1000,"additionalProperties":name}
                }
            }
        }), &["id","map"]),
        edit("set_disclosure_profile",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["recipient","approved_layers"],"properties":{
                    "recipient":name,"approved_layers":{"type":"array","minItems":1,"uniqueItems":true,"items":name}
                }
            }
        }), &["id","record"]),
        edit("set_search_provenance",json!({
            "id":name,"provenance":{"type":"object","additionalProperties":false,
                "required":["source_revision","owner_ids","query_id","query"],"properties":{
                    "source_revision":{"type":"integer","minimum":0,"maximum":18446744073709551615_u64},
                    "owner_ids":{"type":"array","minItems":1,"maxItems":64,"uniqueItems":true,"items":name},
                    "query_id":name,"query":{"type":"object"}
                }
            }
        }), & ["id","provenance"]),
        edit("set_resistance_query",json!({
            "id":name,"query":{"type":"object","additionalProperties":false,
                "required":["expected","candidates"],"properties":{
                    "expected":{"type":"object","additionalProperties":false,"required":["value","unit"],
                        "properties":{"value":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                            "unit":{"enum":["milliohm","ohm","kiloohm"]}}},
                    "candidates":{"type":"object","minProperties":1,"maxProperties":10000,
                        "additionalProperties":{"type":"object","additionalProperties":false,"required":["value","unit"],
                            "properties":{"value":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                                "unit":{"enum":["milliohm","ohm","kiloohm"]}}}}
                }
            }
        }), &["id","query"]),
        edit("set_reference_index",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["reference","projects"],"properties":{
                    "reference":name,"projects":{"type":"object","minProperties":1,"maxProperties":64,
                        "additionalProperties":{"type":"object","minProperties":1,"maxProperties":64,
                            "additionalProperties":{"type":"array","maxItems":10000,"uniqueItems":true,"items":name}}}
                }
            }
        }), &["id","record"]),
        edit("set_campaign_comparison",json!({
            "id":name,"comparison":{"type":"object","additionalProperties":false,
                "required":["baseline_campaign_id","candidate_campaign_id","baseline","candidate"],
                "properties":{"baseline_campaign_id":name,"candidate_campaign_id":name,
                    "baseline":{"type":"object","additionalProperties":false,
                        "required":["failures","exposure_unit_hours"],"properties":{
                            "failures":{"type":"integer","minimum":0},
                            "exposure_unit_hours":{"type":"integer","minimum":1}}},
                    "candidate":{"type":"object","additionalProperties":false,
                        "required":["failures","exposure_unit_hours"],"properties":{
                            "failures":{"type":"integer","minimum":0},
                            "exposure_unit_hours":{"type":"integer","minimum":1}}}}}
        }), &["id","comparison"]),
        edit("set_reliability_exposure_intervals",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,"required":["campaign_id","intervals"],
            "properties":{"campaign_id":name,"intervals":{"type":"object","minProperties":1,"maxProperties":1024,
                "additionalProperties":{"type":"object","additionalProperties":false,
                    "required":["exposure_unit_hours","completion_state"],"properties":{
                        "exposure_unit_hours":{"type":"integer","minimum":1,"maximum":4294967295u64},
                        "completion_state":{"enum":["completed","interrupted","canceled"]}
                    }
                }
            }}}
        }), &["id","record"]),
        edit("set_reliability_rate_estimate",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["exposure_id","classifications","events"],"properties":{
                "exposure_id":name,"classifications":{"type":"object","minProperties":1,"maxProperties":128,
                    "additionalProperties":{"enum":["qualifying","non_product"]}},
                "events":{"type":"object","maxProperties":1024,"additionalProperties":{
                    "type":"object","additionalProperties":false,"required":["unit_id","classification_id"],
                    "properties":{"unit_id":name,"classification_id":name}
                }}
            }}
        }), &["id","record"]),
        edit("set_reliability_confidence_bound",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["exposure_id","observed_events","confidence_level_ppm","method"],"properties":{
                "exposure_id":name,"observed_events":{"type":"integer","const":0},
                "confidence_level_ppm":{"type":"integer","minimum":1,"maximum":999999},
                "method":{"const":"poisson_zero_events_one_sided"}
            }}
        }), &["id","record"]),
        edit("set_reliability_stratified_comparison",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["comparison_id","excluded_strata","observations"],
            "properties":{"comparison_id":name,
                "excluded_strata":{"type":"array","maxItems":1024,"uniqueItems":true,"items":name},
                "observations":{"type":"object","minProperties":1,"maxProperties":1024,"additionalProperties":{
                    "type":"object","additionalProperties":false,"required":["temperature_stratum",
                        "temperature_millicelsius","design_revision","exposure_unit_hours","qualifying_events"],
                    "properties":{"temperature_stratum":name,"temperature_millicelsius":{"type":"integer",
                        "minimum":-273150,"maximum":2147483647},
                        "design_revision":{"type":"integer","minimum":1},
                        "exposure_unit_hours":{"type":"integer","minimum":1,"maximum":4294967295u64},
                        "qualifying_events":{"type":"integer","minimum":0,"maximum":4294967295u64}}
                }}
            }}
        }), &["id","record"]),
        edit("set_offline_note_merge",{
            let packet=json!({"type":"object","additionalProperties":false,"required":["packet_revision","notes"],
                "properties":{"packet_revision":{"type":"integer","minimum":1},"notes":{
                    "type":"object","maxProperties":128,"additionalProperties":{
                        "type":"object","additionalProperties":false,
                        "required":["note_revision","originating_revision","text"],"properties":{
                            "note_revision":{"type":"integer","minimum":1},
                            "originating_revision":{"type":"integer","minimum":1},
                            "text":{"type":"string","minLength":1,"maxLength":4096}
                        }
                    }
                }}});
            json!({"id":name,"record":{"type":"object","additionalProperties":false,
                "required":["packet_id","left","right"],"properties":{
                "packet_id":name,"left":packet,"right":packet}}})
        }, &["id","record"]),
        edit("set_offline_portable_links",{
            let path=json!({"type":"string","minLength":1,"maxLength":512});
            json!({"id":name,"record":{"type":"object","additionalProperties":false,
                "required":["relative_root","links"],"properties":{"relative_root":path,
                    "links":{"type":"object","minProperties":1,"maxProperties":128,"additionalProperties":{
                        "type":"object","additionalProperties":false,"required":["source_member","relative_target","role"],
                        "properties":{"source_member":path,"relative_target":path,"role":name}
                    }}
                }}})
        }, &["id","record"]),
        edit("accept_accessible_review_decision",json!({"id":name,"decision_id":name,
            "reason":{"type":"string","minLength":1,"maxLength":1024}}),&["id","decision_id","reason"]),
        edit("set_accessible_review",json!({"id":name,"record":{"type":"object","additionalProperties":false,
            "required":["sections","findings"],"properties":{"keyboard_navigation":boolean,"reverse_findings":boolean,
                "focus_context":{"type":"object","additionalProperties":false,
                    "properties":{"focus_return_id":name,"filter_after_open":boolean}},
                "decision_form":{"type":"object","additionalProperties":false,"required":["form_id","decision_id","finding_id"],
                    "properties":{"form_id":name,"decision_id":name,"finding_id":name,"reason":{"type":"string","maxLength":1024}}},
                "status_form":{"type":"object","additionalProperties":false,"required":["finding_id"],
                    "properties":{"finding_id":name,"finding_state":{"enum":["pending","reviewed"]}}},
                "sections":{"type":"array","minItems":1,"maxItems":12,"items":{
                    "type":"object","additionalProperties":false,"required":["heading"],
                    "properties":{"section_id":name,"heading":{"type":"string","minLength":1,"maxLength":1024},"hidden":boolean}}},
                "findings":{"type":"array","maxItems":400,"items":{
                    "type":"object","additionalProperties":false,"required":["summary"],
                    "properties":{"summary":{"type":"string","minLength":1,"maxLength":1024},"finding_id":name}}}
            }}}),&["id","record"]),
        edit("set_offline_artifact_manifest",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["bundle_id","relative_root","members"],"properties":{
                    "bundle_id":name,"relative_root":{"type":"string","minLength":1,"maxLength":512},
                    "members":{"type":"object","minProperties":1,"maxProperties":128,"additionalProperties":{
                        "type":"object","additionalProperties":false,
                        "required":["member_role","relative_path","declared_bytes"],"properties":{
                            "member_role":name,"relative_path":{"type":"string","minLength":1,"maxLength":512},
                            "declared_bytes":{"type":"integer","minimum":0},
                            "digest":{"type":"object","additionalProperties":false,"required":["digest_value"],
                                "properties":{"digest_value":{"type":"string","pattern":"^[0-9a-f]{64}$"}}},
                            "membership":{"type":"object","additionalProperties":false,
                                "required":["membership_requirement"],"properties":{
                                    "membership_requirement":{"enum":["required","optional"]}}}
                        }
                    }}
                }}
        }), &["id","record"]),
        edit("set_reliability_cohort_selection",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["cohort_id","design_revision","profile_id","runs"],"properties":{
                    "cohort_id":name,"design_revision":{"type":"integer","minimum":1},"profile_id":name,
                    "runs":{"type":"object","minProperties":1,"maxProperties":256,"additionalProperties":{
                        "type":"object","additionalProperties":false,"required":["design_revision","profile_id","unit_ids"],
                        "properties":{"design_revision":{"type":"integer","minimum":1},"profile_id":name,
                            "unit_ids":{"type":"array","minItems":1,"maxItems":256,"uniqueItems":true,"items":name}}
                    }}
                }}
        }), &["id","record"]),
        edit("set_sample_cohort",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["units","withdrawn"],"properties":{
                    "units":{"type":"array","minItems":1,"maxItems":1024,"uniqueItems":true,"items":name},
                    "withdrawn":{"type":"array","maxItems":1024,"uniqueItems":true,"items":name}
                }
            }
        }), &["id","record"]),
        edit("set_corrective_closure",json!({
            "id":name,"closure":{"type":"object","additionalProperties":false,
                "required":["incident_id","verifications"],
                "properties":{"incident_id":name,"verifications":{
                    "type":"object","minProperties":1,"maxProperties":128,
                    "additionalProperties":{"enum":["pending","passed","failed"]}
                }}
            }
        }), &["id","closure"]),
        edit("set_failure_attachment",json!({
            "id":name,"attachment":{"type":"object","additionalProperties":false,
                "required":["incident_id","relative_path","sha256"],"properties":{
                    "incident_id":name,"relative_path":{"type":"string","minLength":1,"maxLength":512},
                    "sha256":{"type":"string","pattern":"^[a-f0-9]{64}$"}
                }
            }
        }), &["id","attachment"]),
        edit("set_failure_mode_catalog",json!({
            "id":name,"catalog":{"type":"object","additionalProperties":false,
                "required":["modes"],"properties":{
                    "modes":{"type":"object","minProperties":1,"maxProperties":128,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["symptoms"],"properties":{
                                "symptoms":{"type":"array","minItems":1,"maxItems":64,"uniqueItems":true,"items":name}
                            }}}
                }
            }
        }), &["id","catalog"]),
        edit("set_incident_intake",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["source","summary"],
                "properties":{"source":name,"summary":{"type":"string","minLength":1,"maxLength":256}}
            }
        }), &["id","record"]),
        edit("set_service_revision_applicability",json!({
            "id":name,"applicability":{"type":"object","additionalProperties":false,
            "required":["owner_id","unit_id","unit_revision","procedure_id"],
                "properties":{
                    "owner_id":name,"unit_id":name,
                    "unit_revision":{"type":"integer","minimum":1,"maximum":1000000},
                    "procedure_id":name
                }
            }
        }), &["id","applicability"]),
        edit("set_service_measurement_callout",json!({
            "id":name,"callout":{"type":"object","additionalProperties":false,
                "required":["test_pad","reference_pad","expected_mv","tolerance_mv"],"properties":{
                    "test_pad":{"type":"string","minLength":1},
                    "reference_pad":{"type":"string","minLength":1},
                    "expected_mv":{"type":"integer","minimum":-2147483648_i64,"maximum":2147483647},
                    "tolerance_mv":{"type":"integer","minimum":0,"maximum":4294967295_u64}
                }
            }
        }), &["id","callout"]),
        edit("set_service_assembly_unit",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["assembly_id","assembly_revision"],"properties":{
                    "assembly_id":name,"assembly_revision":{"type":"integer","minimum":1,"maximum":4294967295u64}
                }}
        }), &["id","record"]),
        edit("set_service_symptom_review",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["symptom_id","tree_id","check_states"],"properties":{
                "symptom_id":name,"tree_id":name,"check_states":{"type":"object","maxProperties":128,
                    "additionalProperties":{"enum":["candidate","retired"]}}
            }}
        }), &["id","record"]),
        edit("set_service_evidence_freshness",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["case_id","design_revision","observations"],"properties":{
                "case_id":name,"design_revision":{"type":"integer","minimum":1},
                "observations":{"type":"object","minProperties":1,"maxProperties":128,
                    "additionalProperties":{"type":"object","additionalProperties":false,
                        "required":["observed_revision","measured_uv"],"properties":{
                            "observed_revision":{"type":"integer","minimum":1},
                            "measured_uv":{"type":"integer"}
                        }}
                }
            }}
        }), &["id","record"]),
        edit("set_service_disposition_review",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["case_id","verification_id","verification_state"],"properties":{
                "case_id":name,"failure_class":name,"verification_id":name,
                "verification_state":{"enum":["pending","passed","failed"]}
            }}
        }), &["id","record"]),
        edit("set_service_review_decision",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["decision_id","decision_revision","evidence_ids","evidence_confirmed","rationale_required","rationale"],
            "properties":{"decision_id":name,"decision_revision":{"type":"integer","minimum":1},
                "evidence_ids":{"type":"array","maxItems":128,"uniqueItems":true,"items":name},
                "evidence_confirmed":boolean,"rationale_required":boolean,"rationale":{"type":"string","maxLength":2048}
            }}
        }), &["id","record"]),
        edit("set_service_case_link",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["case_id","unit_serial","assembly_revision"],"properties":{
                    "case_id":name,"unit_serial":name,"assembly_revision":{"type":"integer","minimum":1,"maximum":4294967295u64}
                }}
        }), &["id","record"]),
        edit("set_service_symptom_tree",json!({
            "id":name,"tree":{"type":"object","additionalProperties":false,
                "required":["steps","routes"],"properties":{
                    "steps":{"type":"object","minProperties":1,"maxProperties":128,
                        "additionalProperties":{"type":"string","minLength":1,"maxLength":256}},
                    "routes":{"type":"object","minProperties":1,"maxProperties":128,
                        "additionalProperties":{"type":"array","minItems":1,"maxItems":128,"items":name}}
                }
            }
        }), &["id","tree"]),
        edit("set_field_replaceable_unit",json!({
            "id":name,"unit":{"type":"object","additionalProperties":false,
                "required":["owner_id","component_ids","sealed"],"properties":{
                    "owner_id":name,
                    "component_ids":{"type":"array","minItems":1,"uniqueItems":true,"items":name},
                    "sealed":{"type":"boolean"}
                }
            }
        }), & ["id","unit"]),
        edit("set_post_repair_check",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["installation","continuity_result"],"properties":{
                    "installation":name,
                    "continuity_result":{"type":"string","minLength":1,"maxLength":4096}
                }
            }
        }), &["id","check"]),
        edit("set_heat_exposure",json!({
            "id":name,"exposure":{"type":"object","additionalProperties":false,
                "required":["target","prior_cycles","completed_repairs"],"properties":{
                    "target":name,"prior_cycles":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                    "completed_repairs":{"type":"array","maxItems":1000,"uniqueItems":true,"items":name}
                }
            }
        }), &["id","exposure"]),
        edit("set_replacement_orientation",json!({
            "id":name,"orientation":{"type":"object","additionalProperties":false,
                "required":["target","rotation_mdeg","pin_one_pad"],"properties":{
                    "target":name,"rotation_mdeg":{"type":"integer","minimum":0,"maximum":359999},
                    "pin_one_pad":{"type":"string","minLength":1}
                }
            }
        }), &["id","orientation"]),
        edit("set_repair_tool_access",json!({
            "id":name,"region":{"type":"object","additionalProperties":false,
                "required":["target","face","bounds_um"],"properties":{
                    "target":name,"face":{"enum":["top","bottom"]},
                    "bounds_um":{"type":"object","additionalProperties":false,"required":["min","max"],
                        "properties":{
                            "min":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":-200000,"maximum":200000}},
                            "max":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":-200000,"maximum":200000}}
                        }}
                }
            }
        }), &["id","region"]),
        edit("set_removal_sequence",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["requires_removed"],"properties":{
                    "requires_removed":{"type":"object","minProperties":1,"maxProperties":128,
                        "additionalProperties":{"type":"array","uniqueItems":true,"maxItems":127,"items":name}}
                }
            }
        }), &["id","record"]),
        edit("set_lead_time_alternatives",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["item","baseline_lead_time_days","baseline_cost_minor","alternatives"],
                "properties":{
                    "item":name,
                    "baseline_lead_time_days":{"type":"integer","minimum":1,"maximum":3650},
                    "baseline_cost_minor":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                    "alternatives":{"type":"array","minItems":1,"items":{
                        "type":"object","additionalProperties":false,
                        "required":["id","lead_time_days","additional_cost_minor"],
                        "properties":{
                            "id":name,
                            "lead_time_days":{"type":"integer","minimum":1,"maximum":3650},
                            "additional_cost_minor":{"type":"integer","minimum":0,"maximum":4294967295_u64}
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("capture_currency_snapshot",json!({
            "id":name,"snapshot":{"type":"object","additionalProperties":false,
                "required":["source_currency","target_currency","source_minor","numerator","denominator"],
                "properties":{
                    "source_currency":{"type":"string","pattern":"^[A-Z]{3}$"},
                    "target_currency":{"type":"string","pattern":"^[A-Z]{3}$"},
                    "source_minor":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                    "numerator":{"type":"integer","minimum":1,"maximum":4294967295_u64},
                    "denominator":{"type":"integer","minimum":1,"maximum":4294967295_u64}
                }
            }
        }), &["id","snapshot"]),
        edit("set_quantity_price_breaks",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["quote_id","quantity","tiers"],"properties":{
                    "quote_id":name,"quantity":{"type":"integer","minimum":1,"maximum":4294967295_u64},
                    "tiers":{"type":"array","minItems":1,"maxItems":128,"items":{
                        "type":"object","additionalProperties":false,"required":["minimum_quantity","unit_price_minor"],
                        "properties":{
                            "minimum_quantity":{"type":"integer","minimum":1,"maximum":4294967295_u64},
                            "unit_price_minor":{"type":"integer","minimum":0,"maximum":4294967295_u64}
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("set_procurement_bids",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["item_id","comparison_currency","evaluation_day","due_day","required_units","bids"],
                "properties":{"item_id":name,"comparison_currency":{"type":"string","pattern":"^[A-Z]{3}$"},
                    "evaluation_day":{"type":"integer","minimum":0,"maximum":4294967295u64},
                    "due_day":{"type":"integer","minimum":0,"maximum":4294967295u64},
                    "required_units":{"type":"integer","minimum":1,"maximum":1000000},
                    "bids":{"type":"object","minProperties":1,"maxProperties":128,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["quote_id","quote_currency","available_day","available_units"],
                            "properties":{"quote_id":name,"quote_currency":{"type":"string","pattern":"^[A-Z]{3}$"},
                                "available_day":{"type":"integer","minimum":0,"maximum":4294967295u64},
                                "available_units":{"type":"integer","minimum":0,"maximum":4294967295u64}
                            }
                        }
                    }
                }}
        }), &["id","record"]),
        edit("set_dated_supplier_quote",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["item","supplier","issued_day","expires_day","evaluation_day","unit_price_minor"],
                "properties":{
                    "item":name,"supplier":name,
                    "issued_day":{"type":"integer","minimum":0,"maximum":3650},
                    "expires_day":{"type":"integer","minimum":0,"maximum":3650},
                    "evaluation_day":{"type":"integer","minimum":0,"maximum":3650},
                    "unit_price_minor":{"type":"integer","minimum":0,"maximum":4294967295_u64}
                }
            }
        }), &["id","record"]),
        edit("set_shortage_dates",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["item","on_hand","deliveries","jobs"],
                "properties":{
                    "item":name,
                    "on_hand":{"type":"integer","minimum":0,"maximum":1000000},
                    "deliveries":{"type":"array","items":{
                        "type":"object","additionalProperties":false,
                        "required":["delivery","arrival_day","quantity"],"properties":{
                            "delivery":name,
                            "arrival_day":{"type":"integer","minimum":0,"maximum":3650},
                            "quantity":{"type":"integer","minimum":1,"maximum":1000000}
                        }
                    }},
                    "jobs":{"type":"array","minItems":1,"items":{
                        "type":"object","additionalProperties":false,
                        "required":["job","due_day","quantity"],"properties":{
                            "job":name,
                            "due_day":{"type":"integer","minimum":0,"maximum":3650},
                            "quantity":{"type":"integer","minimum":1,"maximum":1000000}
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("set_procurement_stock",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,"required":["item_id","lots"],
            "properties":{"item_id":name,"lots":{"type":"array","minItems":1,"maxItems":256,
                "items":{"type":"object","additionalProperties":false,
                    "required":["stock_lot_id","on_hand_units","exclusions"],
                    "properties":{"stock_lot_id":name,"on_hand_units":{"type":"integer","minimum":0,"maximum":1000000},
                        "exclusions":{"type":"object","maxProperties":128,"additionalProperties":{
                            "type":"object","additionalProperties":false,"required":["kind","units","active"],
                            "properties":{"kind":{"enum":["reserved","quarantined"]},
                                "units":{"type":"integer","minimum":1,"maximum":1000000},"active":boolean}
                        }}
                    }
                }
            }}}
        }), &["id","record"]),
        edit("set_procurement_lead_time",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["job_id","supplier_id","due_day","supplier_lead_days","receiving_days"],
            "properties":{"job_id":name,"supplier_id":name,
                "due_day":{"type":"integer","minimum":0,"maximum":4294967295u64},
                "supplier_lead_days":{"type":"integer","minimum":0,"maximum":4294967295u64},
                "receiving_days":{"type":"integer","minimum":0,"maximum":4294967295u64}
            }}
        }), &["id","record"]),
        edit("set_procurement_pack_plan",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["sku","pack_quantity","shortages"],"properties":{"sku":name,
                "pack_quantity":{"type":"integer","minimum":1,"maximum":1000000},
                "shortages":{"type":"object","minProperties":1,"maxProperties":256,
                    "additionalProperties":{"type":"object","additionalProperties":false,
                        "required":["due_day","shortage_units"],"properties":{
                            "due_day":{"type":"integer","minimum":0,"maximum":4294967295u64},
                            "shortage_units":{"type":"integer","minimum":1,"maximum":1000000}
                        }
                    }
                }
            }}
        }), &["id","record"]),
        edit("set_procurement_demand",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["scenario_id","demand_rows"],"properties":{"scenario_id":name,
                    "demand_rows":{"type":"object","minProperties":1,"maxProperties":256,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["job_id","units","active"],"properties":{"job_id":name,
                                "units":{"type":"integer","minimum":1,"maximum":1000000},"active":boolean}
                        }}
                }}
        }), &["id","record"]),
        edit("set_stock_reservation",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["part","on_hand","jobs"],"properties":{
                    "part":name,
                    "on_hand":{"type":"integer","minimum":0,"maximum":1000000},
                    "jobs":{"type":"array","minItems":1,"items":{
                        "type":"object","additionalProperties":false,
                        "required":["job","quantity"],"properties":{
                            "job":name,
                            "quantity":{"type":"integer","minimum":1,"maximum":1000000}
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("set_unit_conversion",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["item","trays","per_tray"],
                "properties":{
                    "item":name,
                    "trays":{"type":"integer","minimum":1,"maximum":10000},
                    "per_tray":{"type":"integer","minimum":1,"maximum":10000}
                }
            }
        }), &["id","record"]),
        edit("set_recall_scope",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["affected_lot","units"],"properties":{
                    "affected_lot":name,
                    "units":{"type":"array","minItems":1,"items":{
                        "type":"object","additionalProperties":false,
                        "required":["unit","lots"],"properties":{
                            "unit":name,
                            "lots":{"type":"array","minItems":1,"items":name}
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("set_lot_quarantine",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["reel","requested_job","blocked"],"properties":{
                    "reel":name,
                    "requested_job":name,
                    "blocked":boolean
                }
            }
        }), &["id","record"]),
        edit("set_registered_material_reel",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["supplier_lot_id"],"properties":{"supplier_lot_id":name}}
        }), &["id","record"]),
        edit("set_genealogy_placement_history",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["serial_id","selected_placement_revision","placements"],
            "properties":{"serial_id":name,"selected_placement_revision":{"type":"integer","minimum":1},
                "placements":{"type":"object","minProperties":1,"maxProperties":256,
                    "additionalProperties":{"type":"object","additionalProperties":false,
                        "required":["reference","reel_id","placement_revision"],
                        "properties":{"reference":name,"reel_id":name,"placement_revision":{"type":"integer","minimum":1}}
                    }
                }
            }}
        }), &["id","record"]),
        edit("set_genealogy_hold_scope",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["hold_id","hold_roots","genealogy_ids"],"properties":{
                "hold_id":name,"hold_roots":{"type":"object","minProperties":1,"maxProperties":32,
                    "additionalProperties":name},
                "genealogy_ids":{"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,"items":name}
            }}
        }), &["id","record"]),
        edit("set_genealogy_hold_timeline",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,"required":["reel_id","selected_event","decisions"],
        "properties":{"reel_id":name,"selected_event":{"type":"integer","minimum":1},
            "decisions":{"type":"object","minProperties":1,"maxProperties":128,
                "additionalProperties":{"type":"object","additionalProperties":false,
                    "required":["disposition","effective_event"],"properties":{
                        "disposition":{"enum":["hold","release"]},
                        "effective_event":{"type":"integer","minimum":1},"supersedes":name}
                }
            }
        }}
        }), &["id","record"]),
        edit("set_genealogy_release_evidence",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["release_id","required_evidence_ids","evidence_records"],
            "properties":{"release_id":name,"required_evidence_ids":{"type":"object","minProperties":1,
                "maxProperties":64,"additionalProperties":{"enum":["signed_inspection","verified_retest"]}},
                "evidence_records":{"type":"object","maxProperties":128,"additionalProperties":{"oneOf":[
                    {"type":"object","additionalProperties":false,
                        "required":["kind","signer_id","signature_record_id","passed"],
                        "properties":{"kind":{"const":"signed_inspection"},"signer_id":name,
                            "signature_record_id":name,"passed":boolean}},
                    {"type":"object","additionalProperties":false,
                        "required":["kind","retest_run_id","verification_id","passed"],
                        "properties":{"kind":{"const":"verified_retest"},"retest_run_id":name,
                            "verification_id":name,"passed":boolean}}
                ]}}
            }}
        }), &["id","record"]),
        edit("set_genealogy_reel_edges",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["serial_id","edges"],"properties":{"serial_id":name,
                    "edges":{"type":"object","minProperties":1,"maxProperties":128,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["parent_id"],"properties":{"parent_id":name}}}
                }}
        }), &["id","record"]),
        edit("set_placement_genealogy",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["unit","placements"],
                "properties":{
                    "unit":name,
                    "placements":{"type":"array","minItems":1,"items":{
                        "type":"object","additionalProperties":false,
                        "required":["reference","reel"],"properties":{
                            "reference":name,
                            "reel":name
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("set_reel_split",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["parent_reel","parent_quantity","children"],
                "properties":{
                    "parent_reel":name,
                    "parent_quantity":{"type":"integer","minimum":1,"maximum":1000000},
                    "children":{"type":"array","minItems":1,"items":{
                        "type":"object","additionalProperties":false,
                        "required":["reel","quantity"],"properties":{
                            "reel":name,
                            "quantity":{"type":"integer","minimum":1,"maximum":1000000}
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("set_supplier_lot_identity",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["supplier","lot_code","received_units"],
                "properties":{
                    "supplier":name,
                    "lot_code":name,
                    "received_units":{"type":"integer","minimum":1,"maximum":1000000}
                }
            }
        }), &["id","record"]),
        edit("set_inspection_sampling_rule",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["lot","lot_size","sampling_percent","defect_limit"],
                "properties":{
                    "lot":name,
                    "lot_size":{"type":"integer","minimum":1,"maximum":1000000},
                    "sampling_percent":{"type":"integer","minimum":1,"maximum":100},
                    "defect_limit":{"type":"integer","minimum":0,"maximum":1000000}
                }
            }
        }), &["id","record"]),
        edit("set_bridge_annotation",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["package","first_ball","second_ball","resistance_m_ohm"],
                "properties":{
                    "package":name,
                    "first_ball":name,
                    "second_ball":name,
                    "resistance_m_ohm":{"type":"integer","minimum":1,"maximum":100000}
                }
            }
        }), &["id","record"]),
        edit("set_void_fraction_measurement",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["joint","measured_area_mm2","void_area_mm2"],
                "properties":{
                    "joint":name,
                    "measured_area_mm2":{"type":"integer","minimum":1,"maximum":100000},
                    "void_area_mm2":{"type":"integer","minimum":0,"maximum":100000}
                }
            }
        }), &["id","record"]),
        edit("set_view_angle_assignment",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["projection","oblique_deg","azimuth_deg"],
                "properties":{
                    "projection":name,
                    "oblique_deg":{"type":"integer","minimum":0,"maximum":90},
                    "azimuth_deg":{"type":"integer","minimum":0,"maximum":359}
                }
            }
        }), &["id","record"]),
        edit("set_hidden_joint_inventory",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["package","package_type","declared_balls","visible_balls"],
                "properties":{
                    "package":name,
                    "package_type":{"enum":["bga","qfn","lga","pop"]},
                    "declared_balls":{"type":"integer","minimum":1,"maximum":10000},
                    "visible_balls":{"type":"integer","minimum":0,"maximum":10000}
                }
            }
        }), &["id","record"]),
        edit("set_false_positive_disposition",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["waiver","footprint_revision","current_footprint_revision"],
                "properties":{
                    "waiver":name,
                    "footprint_revision":{"type":"integer","minimum":1,"maximum":1000000},
                    "current_footprint_revision":{"type":"integer","minimum":1,"maximum":1000000}
                }
            }
        }), &["id","record"]),
        edit("set_inspection_defect_import",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["inspector","machine_x_mm","machine_y_mm","origin_x_mm",
                    "origin_y_mm","cell_size_mm"],
                "properties":{
                    "inspector":name,
                    "machine_x_mm":{"type":"integer","minimum":0,"maximum":100000},
                    "machine_y_mm":{"type":"integer","minimum":0,"maximum":100000},
                    "origin_x_mm":{"type":"integer","minimum":0,"maximum":100000},
                    "origin_y_mm":{"type":"integer","minimum":0,"maximum":100000},
                    "cell_size_mm":{"type":"integer","minimum":1,"maximum":1000}
                }
            }
        }), &["id","record"]),
        edit("set_occlusion_mask",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["lead","neighbor","lead_height_mm","neighbor_height_mm",
                    "neighbor_distance_mm","occlusion_reach_mm"],
                "properties":{
                    "lead":name,
                    "neighbor":name,
                    "lead_height_mm":{"type":"integer","minimum":1,"maximum":1000},
                    "neighbor_height_mm":{"type":"integer","minimum":1,"maximum":1000},
                    "neighbor_distance_mm":{"type":"integer","minimum":0,"maximum":1000},
                    "occlusion_reach_mm":{"type":"integer","minimum":1,"maximum":1000}
                }
            }
        }), &["id","record"]),
        edit("set_polarity_inspection_region",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["region","diode","base_side","mirrored"],"properties":{
                    "region":name,
                    "diode":name,
                    "base_side":{"enum":["left","right"]},
                    "mirrored":boolean
                }
            }
        }), &["id","record"]),
        edit("set_camera_field_coverage",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["panel","panel_width_mm","field_width_mm","overlap_mm"],
                "properties":{
                    "panel":name,
                    "panel_width_mm":{"type":"integer","minimum":1,"maximum":10000},
                    "field_width_mm":{"type":"integer","minimum":1,"maximum":1000},
                    "overlap_mm":{"type":"integer","minimum":0,"maximum":999}
                }
            }
        }), &["id","record"]),
        edit("set_peak_temperature_review",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["profile","measured_peak_c","ceilings"],"properties":{
                    "profile":name,
                    "measured_peak_c":{"type":"integer","minimum":1,"maximum":1000},
                    "ceilings":{"type":"array","minItems":1,"items":{
                        "type":"object","additionalProperties":false,
                        "required":["component","ceiling_c"],"properties":{
                            "component":name,
                            "ceiling_c":{"type":"integer","minimum":1,"maximum":1000}
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("set_time_above_liquidus",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["zone","liquidus_c","pre_c","post_c","interval_ms"],
                "properties":{
                    "zone":name,
                    "liquidus_c":{"type":"integer","minimum":1,"maximum":1000},
                    "pre_c":{"type":"integer","minimum":0,"maximum":1000},
                    "post_c":{"type":"integer","minimum":1,"maximum":1000},
                    "interval_ms":{"type":"integer","minimum":1,"maximum":100000}
                }
            }
        }), &["id","record"]),
        edit("set_soak_duration",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["zone","soak_low_c","soak_high_c","first_segment_s",
                    "excursion_c","excursion_s","second_segment_s"],
                "properties":{
                    "zone":name,
                    "soak_low_c":{"type":"integer","minimum":0,"maximum":1000},
                    "soak_high_c":{"type":"integer","minimum":1,"maximum":1000},
                    "first_segment_s":{"type":"integer","minimum":1,"maximum":3600},
                    "excursion_c":{"type":"integer","minimum":0,"maximum":1000},
                    "excursion_s":{"type":"integer","minimum":1,"maximum":3600},
                    "second_segment_s":{"type":"integer","minimum":1,"maximum":3600}
                }
            }
        }), &["id","record"]),
        edit("set_ramp_rate_limit",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["zone","start_c","end_c","duration_s","max_rise_c_per_s"],
                "properties":{
                    "zone":name,
                    "start_c":{"type":"integer","minimum":0,"maximum":1000},
                    "end_c":{"type":"integer","minimum":1,"maximum":1000},
                    "duration_s":{"type":"integer","minimum":1,"maximum":3600},
                    "max_rise_c_per_s":{"type":"integer","minimum":1,"maximum":1000}
                }
            }
        }), &["id","record"]),
        edit("set_thermocouple_assignment",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["sensor","site","channel"],"properties":{
                    "sensor":name,
                    "site":{"type":"string","minLength":1},
                    "channel":{"type":"integer","minimum":1,"maximum":16}
                }
            }
        }), &["id","record"]),
        edit("set_print_inspection",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["pad","aperture","measured_deposit_nl"],"properties":{
                    "pad":{"type":"string","minLength":1},
                    "aperture":name,
                    "measured_deposit_nl":{"type":"integer","minimum":1,"maximum":1000000}
                }
            }
        }), &["id","record"]),
        edit("set_deposit_imbalance",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["pad","paired_pad","deposit_nl","paired_deposit_nl"],
                "properties":{
                    "pad":{"type":"string","minLength":1},
                    "paired_pad":{"type":"string","minLength":1},
                    "deposit_nl":{"type":"integer","minimum":1,"maximum":1000000},
                    "paired_deposit_nl":{"type":"integer","minimum":1,"maximum":1000000}
                }
            }
        }), &["id","record"]),
        edit("set_transfer_efficiency",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["aperture","ideal_volume_nl","transfer_percent"],"properties":{
                    "aperture":name,
                    "ideal_volume_nl":{"type":"integer","minimum":1,"maximum":1000000},
                    "transfer_percent":{"type":"integer","minimum":1,"maximum":100}
                }
            }
        }), &["id","record"]),
        edit("set_paste_volume_estimate",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["aperture","aperture_area_mm2","stencil_thickness_um"],"properties":{
                    "aperture":name,
                    "aperture_area_mm2":{"type":"integer","minimum":1,"maximum":1000},
                    "stencil_thickness_um":{"type":"integer","minimum":1,"maximum":1000}
                }
            }
        }), &["id","record"]),
        edit("set_squeegee_travel_limit",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["frame","start_mm","stroke_mm","frame_edge_mm"],"properties":{
                    "frame":name,
                    "start_mm":{"type":"integer","minimum":0,"maximum":999},
                    "stroke_mm":{"type":"integer","minimum":1,"maximum":1000},
                    "frame_edge_mm":{"type":"integer","minimum":1,"maximum":1000}
                }
            }
        }), &["id","record"]),
        edit("set_feeder_slot_assignment",json!({
            "id":name,"assignment":{"type":"object","additionalProperties":false,
                "required":["reels"],"properties":{
                    "reels":{"type":"object","minProperties":1,"maxProperties":32,
                        "additionalProperties":name}
                }
            }
        }), &["id","assignment"]),
        edit("set_retest_lineage",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["unit_serial","original_run","retest_run"],"properties":{
                    "unit_serial":name,"original_run":name,"retest_run":name
                }
            }
        }), &["id","record"]),
        edit("set_failure_localization",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["probe","pad"],"properties":{
                    "probe":name,"pad":{"type":"string","minLength":1}
                }
            }
        }), &["id","record"]),
        edit("set_unit_result_ingestion",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["unit_serial","receipts"],"properties":{
                    "unit_serial":name,
                    "receipts":{"type":"array","minItems":1,"maxItems":1000,"items":{
                        "type":"object","additionalProperties":false,
                        "required":["receipt_id","outcome"],"properties":{
                            "receipt_id":name,"outcome":{"enum":["passed","failed"]}
                        }
                    }}
                }
            }
        }), &["id","record"]),
        edit("set_calibration_reference",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["reference_id","reference_voltage_uv","measured_voltage_uv"],
                "properties":{"reference_id":name,"reference_voltage_uv":{"type":"integer"},
                    "measured_voltage_uv":{"type":"integer"}}
            }
        }), &["id","record"]),
        edit("set_calibration_uncertainty",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,"required":["range_id","contributors"],
            "properties":{"range_id":name,"contributors":{"type":"object","minProperties":1,"maxProperties":32,
                "additionalProperties":{"type":"object","additionalProperties":false,
                    "required":["standard_uncertainty_uv"],"properties":{
                        "standard_uncertainty_uv":{"type":"integer","minimum":0,"maximum":4294967295u64}
                    }
                }
            }}},
        }), &["id","record"]),
        edit("set_calibration_channel_mapping",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,"required":["fixture_id","channel_id","channels"],
            "properties":{"fixture_id":name,"channel_id":name,
                "channels":{"type":"object","minProperties":1,"maxProperties":32,
                    "additionalProperties":{"type":"object","additionalProperties":false,
                        "required":["endpoint_id"],"properties":{"endpoint_id":{"type":"string","minLength":3}}
                    }
                }
            }},
        }), &["id","record"]),
        edit("set_calibration_applicability",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
            "required":["channel_id","range_id","min_temperature_millicelsius",
                "max_temperature_millicelsius","run_temperatures_millicelsius"],
            "properties":{"channel_id":name,"range_id":name,
                "min_temperature_millicelsius":{"type":"integer","minimum":-273150,"maximum":2147483647},
                "max_temperature_millicelsius":{"type":"integer","minimum":-273150,"maximum":2147483647},
                "run_temperatures_millicelsius":{"type":"object","minProperties":1,"maxProperties":32,
                    "additionalProperties":{"type":"integer","minimum":-273150,"maximum":2147483647}}
            }},
        }), &["id","record"]),
        edit("set_measurement_batch",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,"required":["batch_id","samples"],
                "properties":{"batch_id":name,"samples":{"type":"object","minProperties":1,"maxProperties":1024,
                    "additionalProperties":{"type":"object","additionalProperties":false,
                        "required":["sample_time_us","reading"],
                        "properties":{"sample_time_us":{"type":"integer","minimum":0},
                            "reading":{"type":"object","additionalProperties":false,
                                "required":["run_id","channel_id","literal","unit"],
                                "properties":{"run_id":name,"channel_id":name,
                                    "literal":{"type":"string","maxLength":40},"unit":{"enum":["V","mV","A"]}}
                            }}
                    }
                }}
            }
        }), &["id","record"]),
        edit("set_measurement_keys",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,"required":["aliases"],
                "properties":{"aliases":{"type":"object","minProperties":1,"maxProperties":128,
                    "additionalProperties":{"type":"object","additionalProperties":false,
                        "required":["run_id","canonical_endpoint"],
                        "properties":{"run_id":name,"canonical_endpoint":{"type":"string","minLength":3}}
                    }
                }}
            }
        }), &["id","record"]),
        edit("set_measurement_readings",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,"required":["readings"],
                "properties":{"presentation":{"type":"object","additionalProperties":false,
                    "required":["reading_id","increment_literal","rounding_mode"],
                    "properties":{"reading_id":name,"increment_literal":{"type":"string","maxLength":40},
                        "rounding_mode":{"enum":["half_up","half_even"]}}},
                    "comparison":{"type":"object","additionalProperties":false,
                    "required":["left","right"],"properties":{"left":name,"right":name}},
                    "readings":{"type":"object","minProperties":1,"maxProperties":128,
                    "additionalProperties":{"type":"object","additionalProperties":false,
                        "required":["run_id","channel_id","literal","unit"],
                        "properties":{"run_id":name,"channel_id":name,"literal":{"type":"string","maxLength":40},
                            "unit":{"enum":["mV","V","A"]}}
                    }
                }}
            }
        }), &["id","record"]),
        edit("set_calibration_fixture_profile",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["fixture_id","channel_id","profile_id","raw_uv","profiles"],
                "properties":{"fixture_id":name,"channel_id":name,"profile_id":name,
                    "raw_uv":{"type":"integer"},"profiles":{"type":"object","minProperties":1,
                        "maxProperties":32,"additionalProperties":{"type":"integer"}}}
            }
        }), &["id","record"]),
        edit("set_calibration_expiry",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["calibration_day","valid_days","measurement_day"],"properties":{
                    "calibration_day":{"type":"integer","minimum":0,"maximum":1000000},
                    "valid_days":{"type":"integer","minimum":1,"maximum":3650},
                    "measurement_day":{"type":"integer","minimum":0,"maximum":1000000},
                }
            }
        }), &["id","record"]),
        edit("set_station_identity",json!({
            "id":name,"record":{"type":"object","additionalProperties":false,
                "required":["stations"],"properties":{
                    "stations":{"type":"object","minProperties":1,"maxProperties":32,
                        "additionalProperties":name}
                }
            }
        }), &["id","record"]),
        edit("set_functional_resource_binding",json!({
            "id":name,"binding":{"type":"object","additionalProperties":false,
                "required":["steps"],"properties":{
                    "steps":{"type":"object","minProperties":1,"maxProperties":1024,
                        "additionalProperties":name}
                }
            }
        }), &["id","binding"]),
        edit("set_boundary_scan_bypass_plan",json!({
            "id":name,"plan":{"type":"object","additionalProperties":false,
                "required":["chain_id","by_device"],"properties":{
                    "chain_id":name,"by_device":{"type":"object","minProperties":1,"maxProperties":128,
                        "additionalProperties":{"oneOf":[
                            {"type":"object","additionalProperties":false,"required":["mode"],"properties":{"mode":{"const":"bypass"}}},
                            {"type":"object","additionalProperties":false,"required":["mode","bits"],
                                "properties":{"mode":{"const":"register"},"bits":{"type":"integer","minimum":1,"maximum":65535}}}
                        ]}}
                }
            }
        }), &["id","plan"]),
        edit("set_boundary_scan_instruction_lengths",json!({
            "id":name,"lengths":{"type":"object","additionalProperties":false,
                "required":["chain_id","bits_by_device"],"properties":{
                    "chain_id":name,"bits_by_device":{"type":"object","minProperties":1,"maxProperties":128,
                        "additionalProperties":{"type":"integer","minimum":1,"maximum":1024}},
                }
            }
        }), &["id","lengths"]),
        edit("set_boundary_scan_chain",json!({
            "id":name,"chain":{"type":"object","additionalProperties":false,
                "required":["devices"],"properties":{
                    "devices":{"type":"array","minItems":1,"maxItems":128,"items":{
                        "type":"object","additionalProperties":false,"required":["component","tdi_pad","tdo_pad"],
                        "properties":{"component":name,"tdi_pad":name,"tdo_pad":name}
                    }}
                }
            }
        }), &["id","chain"]),
        edit("set_bsdl_package_map",json!({
            "id":name,"map":{"type":"object","additionalProperties":false,
                "required":["component","package","pins"],"properties":{
                    "component":name,"package":name,
                    "pins":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["pad","cell"],"properties":{
                                "pad":name,"cell":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                            }}
                    }
                }
            }
        }), &["id","map"]),
        edit("set_flying_probe_isolation",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["first_pad","second_pad"],
                "properties":{"first_pad":{"type":"string","minLength":1},"second_pad":{"type":"string","minLength":1}}
            }
        }), &["id","check"]),
        edit("set_flying_probe_continuity",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["net","anchor_pad"],"properties":{"net":name,"anchor_pad":{"type":"string","minLength":1}}
            }
        }), &["id","check"]),
        edit("set_flying_probe_visits",json!({
            "id":name,"plan":{"type":"object","additionalProperties":false,
                "required":["reach_plan","targets"],"properties":{
                    "reach_plan":name,
                    "targets":{"type":"array","minItems":1,"maxItems":1000,"items":name},
                }
            }
        }), &["id","plan"]),
        edit("set_flying_probe_lift",json!({
            "id":name,"plan":{"type":"object","additionalProperties":false,
                "required":["side","clearance_um","minimum_lift_um"],"properties":{
                    "side":{"enum":["top","bottom"]},
                    "clearance_um":{"type":"integer","minimum":1,"maximum":100000},
                    "minimum_lift_um":{"type":"integer","minimum":0,"maximum":100000},
                }
            }
        }), &["id","plan"]),
        edit("set_flying_probe_reach",json!({
            "id":name,"plan":{"type":"object","additionalProperties":false,
                "required":["heads","targets"],"properties":{
                    "heads":{"type":"object","minProperties":1,"maxProperties":32,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["side","bounds_um"],"properties":{
                                "side":{"enum":["top","bottom"]},
                                "bounds_um":{"type":"object","additionalProperties":false,"required":["min","max"],"properties":{
                                    "min":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":-200000,"maximum":200000}},
                                    "max":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":-200000,"maximum":200000}},
                                }}
                            }}
                    },
                    "targets":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["side","at_um"],"properties":{
                                "side":{"enum":["top","bottom"]},
                                "at_um":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":-200000,"maximum":200000}},
                            }}
                    }
                }
            }
        }), &["id","plan"]),
        edit("set_fixture_drill_chart",json!({
            "id":name,"chart":{"type":"object","additionalProperties":false,
                "required":["probe_diameters_um"],"properties":{
                    "probe_diameters_um":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"type":"integer","minimum":1,"maximum":25000}},
                }
            }
        }), &["id","chart"]),
        edit("set_fixture_force_budget",json!({
            "id":name,"budget":{"type":"object","additionalProperties":false,
                "required":["limit_mn","spring_forces_mn"],"properties":{
                    "limit_mn":{"type":"integer","minimum":0},
                    "spring_forces_mn":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"type":"integer","minimum":0,"maximum":4294967295_u64}},
                }
            }
        }), &["id","budget"]),
        edit("set_fixture_support_post",json!({
            "id":name,"post":{"type":"object","additionalProperties":false,
                "required":["at_um","diameter_um"],"properties":{
                    "at_um":{"type":"array","minItems":2,"maxItems":2,
                        "items":{"type":"integer","minimum":-200000,"maximum":200000}},
                    "diameter_um":{"type":"integer","minimum":1,"maximum":25000},
                }
            }
        }), &["id","post"]),
        edit("set_fixture_spring_check",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["pad","free_height_um","working_height_um","minimum_compression_um","maximum_compression_um"],
                "properties":{
                    "pad":{"type":"string","minLength":1},
                    "free_height_um":{"type":"integer","minimum":1,"maximum":4294967295_u64},
                    "working_height_um":{"type":"integer","minimum":1,"maximum":4294967295_u64},
                    "minimum_compression_um":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                    "maximum_compression_um":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                }
            }
        }), &["id","check"]),
        edit("set_fixture_datums",json!({
            "id":name,"datums":{"type":"object","additionalProperties":false,
                "required":["origin_hole","x_axis_hole","orientation_hole"],"properties":{
                    "origin_hole":name,"x_axis_hole":name,"orientation_hole":name,
                }}
        }), &["id","datums"]),
        edit("set_probe_selection",json!({
            "id":name,"plan":{"type":"object","additionalProperties":false,
                "required":["required_pads","setups"],"properties":{
                    "required_pads":{"type":"array","minItems":1,"maxItems":12,"uniqueItems":true,
                        "items":{"type":"string","minLength":1}},
                    "setups":{"type":"object","minProperties":1,"maxProperties":16,
                        "additionalProperties":{"type":"object","additionalProperties":false,"required":["cost_units","pads"],
                            "properties":{"cost_units":{"type":"integer","minimum":0,"maximum":4294967295_u64},
                                "pads":{"type":"array","minItems":1,"maxItems":12,"uniqueItems":true,
                                    "items":{"type":"string","minLength":1}}
                            }
                        }
                    }
                }}
        }), &["id","plan"]),
        edit("set_probe_spacing",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["side","minimum_um","targets"],"properties":{
                    "side":{"enum":["top","bottom"]},
                    "minimum_um":{"type":"integer","minimum":1,"maximum":100000},
                    "targets":{"type":"array","minItems":2,"maxItems":2,"items":{
                        "type":"object","additionalProperties":false,"required":["pad","alternate_offsets_um"],
                        "properties":{"pad":{"type":"string","minLength":1},"alternate_offsets_um":{
                            "type":"array","maxItems":8,"items":{"type":"array","minItems":2,"maxItems":2,
                                "items":{"type":"integer","minimum":-25000,"maximum":25000}}
                        }}
                    }}
                }}
        }), &["id","check"]),
        edit("set_probe_approach",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["pad","approach_sides"],"properties":{
                    "pad":{"type":"string","minLength":1},
                    "approach_sides":{"type":"array","minItems":1,"maxItems":2,"uniqueItems":true,
                        "items":{"enum":["top","bottom"]}}
                }}
        }), &["id","check"]),
        edit("set_probe_tip_check",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["pad","side","diameter_um"],"properties":{
                    "pad":{"type":"string","minLength":1},
                    "side":{"enum":["top","bottom"]},
                    "diameter_um":{"type":"integer","minimum":1,"maximum":25000}
                }}
        }), &["id","check"]),
        edit("set_probe_coverage",json!({
            "id":name,"objective":{"type":"object","additionalProperties":false,
                "required":["nets","targets"],"properties":{
                    "nets":{"type":"array","minItems":1,"maxItems":1000,"uniqueItems":true,"items":name},
                    "targets":{"type":"array","maxItems":4000,"uniqueItems":true,"items":{"type":"string","minLength":1}}
                }}
        }), &["id","objective"]),
        edit("retire_board_serial",json!({
            "id":name,"batch_id":name,
            "slot":{"type":"integer","minimum":0,"maximum":4294967295u64},
            "reason":{"type":"string","minLength":1}
        }), &["id","batch_id","slot","reason"]),
        edit("set_serial_data_matrix",json!({
            "id":name,"mark":{"type":"object","additionalProperties":false,
                "required":["panel_id","cell_id","module_um"],"properties":{
                    "panel_id":name,"cell_id":name,"module_um":{"type":"integer","minimum":1,"maximum":10000}
                }}
        }), &["id","mark"]),
        edit("set_serial_legend",json!({
            "id":name,"legend":{"type":"object","additionalProperties":false,
                "required":["panel_id","cell_id","label_prefix","height_um"],"properties":{
                    "panel_id":name,"cell_id":name,"label_prefix":{"type":"string","maxLength":64},
                    "height_um":{"type":"integer","minimum":1,"maximum":200000}
                }}
        }), &["id","legend"]),
        edit("set_panel_serial_mapping",json!({
            "id":name,"panel":{"type":"object","additionalProperties":false,
                "required":["batch_id","rows","columns","rotations_deg","slots"],"properties":{
                    "batch_id":name,"rows":{"type":"integer","minimum":1,"maximum":32},
                    "columns":{"type":"integer","minimum":1,"maximum":32},
                    "rotations_deg":{"type":"object","additionalProperties":{"enum":[0,90,180,270]}},
                    "slots":{"type":"object","minProperties":1,"maxProperties":100,
                        "additionalProperties":{"type":"integer","minimum":0,"maximum":4294967295u64}}
                }}
        }), &["id","panel"]),
        edit("set_board_serial_batch",json!({
            "id":name,"batch":{"type":"object","additionalProperties":false,
                "required":["prefix","first","count","minimum_width"],"properties":{
                    "prefix":name,"first":{"type":"integer","minimum":0},
                    "count":{"type":"integer","minimum":1,"maximum":4294967295u64},
                    "minimum_width":{"type":"integer","minimum":1,"maximum":20}
                }}
        }), &["id","batch"]),
        edit("set_coupon_removal_boundary",json!({
            "id":name,"rail_id":name,"coupon_id":name,
            "bounds_mm":{"type":"object","additionalProperties":false,"required":["min","max"],
                "properties":{"min":point,"max":point}}
        }), &["id","rail_id","coupon_id","bounds_mm"]),
        edit("set_coupon_registration",json!({
            "id":name,"pattern":{"type":"object","additionalProperties":false,
                "required":["rail_id","coupon_id","markers"],"properties":{
                    "rail_id":name,"coupon_id":name,"markers":{"type":"object","minProperties":1,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["layer","at_um","diameter_um"],"properties":{
                                "layer":name,"at_um":coupon_point_um,
                                "diameter_um":{"type":"integer","minimum":1,"maximum":4294967295u64}
                            }}}
                }}
        }), &["id","pattern"]),
        edit("set_coupon_via_chain",json!({
            "id":name,"chain":{"type":"object","additionalProperties":false,
                "required":["rail_id","coupon_id","transitions","links"],"properties":{
                    "rail_id":name,"coupon_id":name,
                    "transitions":{"type":"array","minItems":1,"maxItems":256,"items":{
                        "type":"object","additionalProperties":false,"required":["id","at_um","from_layer","to_layer"],
                        "properties":{"id":name,"at_um":coupon_point_um,"from_layer":name,"to_layer":name}
                    }},
                    "links":{"type":"array","maxItems":255,"items":{
                        "type":"object","additionalProperties":false,"required":["from_um","to_um","layer"],
                        "properties":{"from_um":coupon_point_um,"to_um":coupon_point_um,"layer":name}
                    }}
                }}
        }), &["id","chain"]),
        edit("set_coupon_impedance_witness",json!({
            "id":name,"rail_id":name,"coupon_id":name,"source_track_id":name,"origin_mm":point
        }), &["id","rail_id","coupon_id","source_track_id","origin_mm"]),
        edit("set_coupon_rail",json!({
            "id":name,"reserved":boolean,
            "bounds_mm":{"type":"object","additionalProperties":false,"required":["min","max"],
                "properties":{"min":point,"max":point}},
            "coupons_mm":{"type":"object","maxProperties":64,"additionalProperties":{
                "type":"object","additionalProperties":false,"required":["min","max"],
                "properties":{"min":point,"max":point}}}
        }), &["id","reserved","bounds_mm","coupons_mm"]),
        edit("set_hdi_via_fill_requirement",json!({
            "id":name,"requirement":{"type":"object","additionalProperties":false,
                "required":["via_id","ball_pad","fill"],"properties":{
                    "via_id":name,"ball_pad":text,"fill":{"enum":["open","filled","unspecified"]}
                }}
        }), &["id","requirement"]),
        edit("set_hdi_stagger_check",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["drills","centers_um","minimum_um"],"properties":{
                    "drills":{"type":"array","minItems":2,"maxItems":2,"uniqueItems":true,"items":name},
                    "centers_um":{"type":"array","minItems":2,"maxItems":2,"items":{
                        "type":"array","minItems":2,"maxItems":2,"items":{
                            "type":"integer","minimum":-200000,"maximum":200000}}},
                    "minimum_um":{"type":"integer","minimum":1,"maximum":4294967295u64}
                }}
        }), &["id","check"]),
        edit("set_hdi_capture_stack",json!({
            "id":name,"stack":{"type":"object","additionalProperties":false,
                "required":["drill_ids","land_layers"],"properties":{
                    "drill_ids":{"type":"array","minItems":1,"maxItems":64,"uniqueItems":true,"items":name},
                    "land_layers":{"type":"array","uniqueItems":true,"items":name}
                }}
        }), &["id","stack"]),
        edit("set_hdi_laser_drill",json!({
            "id":name,"drill":{"type":"object","additionalProperties":false,
                "required":["plan_id","stage_id","entry_layer","span"],"properties":{
                    "plan_id":name,"stage_id":name,"entry_layer":name,
                    "span":{"type":"object","additionalProperties":false,"required":["from","to"],
                        "properties":{"from":name,"to":name}}
                }}
        }), &["id","drill"]),
        edit("set_hdi_lamination_plan",json!({
            "id":name,"plan":{"type":"object","additionalProperties":false,"required":["stages"],
                "properties":{"stages":{"type":"array","minItems":1,"maxItems":64,"items":{
                    "type":"object","additionalProperties":false,"required":["id","present_layers","buried_spans"],
                    "properties":{"id":name,"present_layers":{"type":"array","minItems":1,"uniqueItems":true,"items":name},
                        "buried_spans":{"type":"object","additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["from","to"],"properties":{"from":name,"to":name}}}
                    }
                }}}}
        }), &["id","plan"]),
        edit("set_fold_flat_recovery",json!({
            "id":name,"recovery":{"type":"object","additionalProperties":false,
                "required":["pose_id","marker_ids"],"properties":{
                    "pose_id":name,"marker_ids":{"type":"array","minItems":1,"maxItems":1000,
                        "uniqueItems":true,"items":name}
                }}
        }), &["id","recovery"]),
        edit("set_fold_sequence",json!({
            "id":name,"sequence":{"type":"object","additionalProperties":false,
                "required":["stages","envelopes"],"properties":{
                    "stages":{"type":"array","minItems":2,"maxItems":32,"uniqueItems":true,"items":name},
                    "envelopes":{"type":"object","minProperties":2,"maxProperties":64,"additionalProperties":{
                        "type":"object","additionalProperties":false,"required":["min_um","max_um"],
                        "properties":{"hinge_id":{"anyOf":[name,{"type":"null"}]},
                            "min_um":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"integer"}},
                            "max_um":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"integer"}}
                        }}}
                }}
        }), &["id","sequence"]),
        edit("set_fold_component_pose",json!({
            "id":name,"component_pose":{"type":"object","additionalProperties":false,
                "required":["pose_id","component","hinge_id"],"properties":{
                    "pose_id":name,"component":name,"hinge_id":name
                }}
        }), &["id","component_pose"]),
        edit("set_fold_pose",json!({
            "id":name,"pose":{"type":"object","additionalProperties":false,
                "required":["graph_id","angles_mdeg","markers"],"properties":{
                    "graph_id":name,"angles_mdeg":{"type":"object","maxProperties":256,
                        "additionalProperties":{"type":"integer","minimum":-180000,"maximum":180000}},
                    "markers":{"type":"object","maxProperties":1000,
                        "additionalProperties":{"type":"object","additionalProperties":false,
                            "required":["hinge_id","flat_um"],"properties":{
                                "hinge_id":name,"flat_um":{"type":"array","minItems":3,"maxItems":3,
                                    "items":{"type":"integer","minimum":-200000,"maximum":200000}}
                            }}}
                }}
        }), &["id","pose"]),
        edit("set_fold_hinge_graph",json!({
            "id":name,"graph":{"type":"object","additionalProperties":false,"required":["hinges"],
                "properties":{"hinges":{"type":"object","minProperties":1,"maxProperties":256,
                    "additionalProperties":{"type":"object","additionalProperties":false,
                        "required":["bend_axis_id"],"properties":{
                            "bend_axis_id":name,"parent":{"anyOf":[name,{"type":"null"}]}
                        }}
                }}}
        }), &["id","graph"]),
        edit("set_flex_stiffener",json!({
            "id":name,"region_id":name,"side":{"enum":["top","bottom"]},
            "bounds_mm":{"type":"object","additionalProperties":false,"required":["min","max"],
                "properties":{"min":point,"max":point}}
        }), &["id","region_id","side","bounds_mm"]),
        edit("set_flex_bend_radius",json!({
            "id":name,"radius":{"type":"object","additionalProperties":false,
                "required":["axis_id","proposed_um","minimum_um"],"properties":{
                    "axis_id":name,
                    "proposed_um":{"type":"integer","minimum":1,"maximum":4294967295u64},
                    "minimum_um":{"type":"integer","minimum":1,"maximum":4294967295u64}
                }}
        }), &["id","radius"]),
        edit("set_flex_bend_axis",json!({
            "id":name,"region_id":name,
            "endpoints_mm":{"type":"array","minItems":2,"maxItems":2,"items":point}
        }), &["id","region_id","endpoints_mm"]),
        edit("set_flex_layer_availability",json!({
            "id":name,"availability":{"type":"object","additionalProperties":false,
                "required":["region_id","seam","flex_layers"],"properties":{
                    "region_id":name,"seam":{"enum":["left","right","bottom","top"]},
                    "flex_layers":{"type":"array","uniqueItems":true,"items":name}
                }}
        }), &["id","availability"]),
        edit("set_flex_region",json!({
            "id":name,
            "bounds_mm":{"type":"object","additionalProperties":false,"required":["min","max"],
                "properties":{"min":point,"max":point}},
            "bend_zone_mm":{"type":"object","additionalProperties":false,"required":["min","max"],
                "properties":{"min":point,"max":point}}
        }), &["id","bounds_mm","bend_zone_mm"]),
        edit("set_channel_uncertainty",json!({
            "id":name,"budget":{"type":"object","additionalProperties":false,
                "required":["pair_id","limit_fs","contributions_fs"],"properties":{
                    "pair_id":name,"limit_fs":{"type":"integer","minimum":0},
                    "contributions_fs":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"anyOf":[{"type":"null"},{"type":"object","additionalProperties":false,
                            "required":["lower_fs","upper_fs"],"properties":{
                                "lower_fs":{"type":"integer","minimum":0},"upper_fs":{"type":"integer","minimum":0}
                            }}]}}
                }}
        }), &["id","budget"]),
        edit("set_channel_deskew_window",json!({
            "id":name,"window":{"type":"object","additionalProperties":false,
                "required":["reference_lane","window_fs","lane_delays_fs"],"properties":{
                    "reference_lane":name,"window_fs":{"type":"integer","minimum":0},
                    "lane_delays_fs":{"type":"object","minProperties":2,"maxProperties":1000,
                        "additionalProperties":{"type":"integer","minimum":0}}
                }}
        }), &["id","window"]),
        edit("set_channel_cable_delay",json!({
            "id":name,"cable":{"type":"object","additionalProperties":false,
                "required":["pair_id","length_um","propagation_fs_per_mm"],"properties":{
                    "pair_id":name,"length_um":{"type":"integer","minimum":1},
                    "propagation_fs_per_mm":{"type":"integer","minimum":1}
                }}
        }), &["id","cable"]),
        edit("set_channel_package_skew",json!({
            "id":name,"package":{"type":"object","additionalProperties":false,
                "required":["pair_id","offsets_fs"],"properties":{
                    "pair_id":name,"offsets_fs":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"type":"integer"}}
                }}
        }), &["id","package"]),
        edit("set_channel_connector_delays",json!({
            "id":name,"connectors":{"type":"object","additionalProperties":false,
                "required":["pair_id","delays_fs"],"properties":{
                    "pair_id":name,"delays_fs":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"type":"integer","minimum":0}}
                }}
        }), &["id","connectors"]),
        edit("set_clock_domain_crossing",json!({
            "id":name,"crossing":{"type":"object","additionalProperties":false,
                "required":["signal","from_domain","to_domain"],"properties":{
                    "signal":name,"from_domain":name,"to_domain":name,
                    "synchronizer":{"anyOf":[name,{"type":"null"}]}
                }}
        }), &["id","crossing"]),
        edit("set_clock_jitter_budget",json!({
            "id":name,"budget":{"type":"object","additionalProperties":false,
                "required":["source_id","limit_fs","contributions_fs"],"properties":{
                    "source_id":name,"limit_fs":{"type":"integer","minimum":0},
                    "contributions_fs":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"anyOf":[{"type":"integer","minimum":0},{"type":"null"}]}}
                }}
        }), &["id","budget"]),
        edit("set_clock_fanout_limit",json!({
            "id":name,"limit":{"type":"object","additionalProperties":false,
                "required":["source_id","max_loads"],"properties":{
                    "source_id":name,"max_loads":{"type":"integer","minimum":0,"maximum":65535}
                }}
        }), &["id","limit"]),
        edit("set_clock_divider_chain",json!({
            "id":name,"chain":{"type":"object","additionalProperties":false,
                "required":["source_id","stages"],"properties":{
                    "source_id":name,"stages":{"type":"array","minItems":1,"maxItems":64,
                        "items":{"type":"object","additionalProperties":false,"required":["id","divide_by"],
                            "properties":{"id":name,"divide_by":{"type":"integer","minimum":1,"maximum":4294967295u64}}}}
                }}
        }), &["id","chain"]),
        edit("set_clock_source",json!({
            "id":name,"source":{"type":"object","additionalProperties":false,
                "required":["oscillator","frequency_hz","buffers"],"properties":{
                    "oscillator":name,"frequency_hz":{"type":"integer","minimum":1},
                    "buffers":{"type":"array","maxItems":1000,"uniqueItems":true,"items":name}
                }}
        }), &["id","source"]),
        edit("set_tolerance_yield_study",json!({
            "id":name,"study":{"type":"object","additionalProperties":false,
                "required":["cases"],"properties":{
                    "cases":{"type":"object","minProperties":1,"maxProperties":10000,
                        "additionalProperties":{"enum":["pass","fail"]}}
                }}
        }), &["id","study"]),
        edit("set_tolerance_corner_plan",json!({
            "id":name,"plan":{"type":"object","additionalProperties":false,
                "required":["corners"],"properties":{
                    "corners":{"type":"object","minProperties":1,"maxProperties":1000,
                        "additionalProperties":{"type":"object","minProperties":1,"maxProperties":32,
                            "additionalProperties":{"type":"integer","minimum":0}}}
                }}
        }), &["id","plan"]),
        edit("set_tolerance_sample_set",json!({
            "id":name,"samples":{"type":"object","additionalProperties":false,
                "required":["variation_id","seed","sample_count","algorithm"],"properties":{
                    "variation_id":name,"seed":{"type":"integer","minimum":0},
                    "sample_count":{"type":"integer","minimum":1,"maximum":5000},
                    "algorithm":{"enum":["splitmix64_v1"]}
                }}
        }), &["id","samples"]),
        edit("set_correlated_tolerance",json!({
            "id":name,"variation":{"type":"object","additionalProperties":false,
                "required":["members","position_ppm"],"properties":{
                    "members":{"type":"array","minItems":2,"maxItems":1000,"uniqueItems":true,"items":name},
                    "position_ppm":{"type":"integer","minimum":-1000000,"maximum":1000000}
                }}
        }), &["id","variation"]),
        edit("set_component_tolerance",json!({
            "component":name,"range":{"type":"object","additionalProperties":false,
                "required":["unit","nominal","tolerance_ppm"],"properties":{
                    "unit":{"enum":["microohm","femtofarad","picohenry"]},
                    "nominal":{"type":"integer","minimum":1,"maximum":9223372036854775807u64},
                    "tolerance_ppm":{"type":"integer","minimum":0,"maximum":1000000}
                }}
        }), &["component","range"]),
        edit("set_waveform_alignment",json!({
            "id":name,"alignment":{"type":"object","additionalProperties":false,
                "required":["reference_crossing_id","observed_crossing_id"],"properties":{
                    "reference_crossing_id":name,"observed_crossing_id":name
                }}
        }), &["id","alignment"]),
        edit("set_waveform_settling_check",json!({
            "id":name,"check":{"type":"object","additionalProperties":false,
                "required":["trace_id","target_uv","tolerance_uv","dwell_ns"],"properties":{
                    "trace_id":name,"target_uv":{"type":"integer"},
                    "tolerance_uv":{"type":"integer","minimum":0},
                    "dwell_ns":{"type":"integer","minimum":1}
                }}
        }), &["id","check"]),
        edit("set_waveform_pulse_width",json!({
            "id":name,"pulse":{"type":"object","additionalProperties":false,
                "required":["trace_id","threshold_uv"],"properties":{
                    "trace_id":name,"threshold_uv":{"type":"integer"}
                }}
        }), &["id","pulse"]),
        edit("set_waveform_crossing",json!({
            "id":name,"crossing":{"type":"object","additionalProperties":false,
                "required":["trace_id","threshold_uv","edge"],"properties":{
                    "trace_id":name,"threshold_uv":{"type":"integer"},
                    "edge":{"enum":["rising","falling"]}
                }}
        }), &["id","crossing"]),
        edit("set_voltage_trace",json!({
            "id":name,"trace":{"type":"object","additionalProperties":false,
                "required":["unit","samples"],"properties":{
                    "unit":{"enum":["V","mV","uV"]},
                    "samples":{"type":"array","minItems":1,"maxItems":100000,"items":{
                        "type":"object","additionalProperties":false,"required":["time_ns","value"],
                        "properties":{
                            "time_ns":{"type":"integer","minimum":0,"maximum":1000000000000000u64},
                            "value":{"type":"integer"}
                        }
                    }}
                }}
        }), &["id","trace"]),
        edit("record_experiment_run",json!({
            "id":name,"plan_id":name,"completed_jobs":{"type":"array","uniqueItems":true,
                "items":{"type":"string","minLength":1}}
        }), &["id","plan_id","completed_jobs"]),
        edit("set_experiment_parameter_plan",json!({
            "id":name,"plan":{"type":"object","additionalProperties":false,
                "required":["parameter_values","corners"],"properties":{
                    "parameter_values":{"type":"object","minProperties":1,"maxProperties":32,
                        "additionalProperties":{"type":"array","minItems":1,"uniqueItems":true,
                            "items":{"type":"integer"}}},
                    "corners":{"type":"array","minItems":1,"uniqueItems":true,"items":name}
                }}
        }), &["id","plan"]),
        edit("set_simulator_adapter",json!({"id":name,"adapter":object(json!({
            "analyses":{"type":"array","minItems":1,"maxItems":3,"uniqueItems":true,
                "items":{"enum":["dc","transient","ac"]}},
            "timeout_ms":{"type":"integer","minimum":1,"maximum":30000},
            "output_bytes":{"type":"integer","minimum":1,"maximum":262144}}),
            &["analyses","timeout_ms","output_bytes"])}), &["id","adapter"]),
        edit("set_simulator_capture",json!({"id":name,"capture":object(json!({
            "adapter":name,"analysis":{"enum":["dc","transient","ac"]},"experiment":name,
            "exit_status":{"type":["integer","null"]},"timeout_ms":{"type":"integer","minimum":1,"maximum":30000},"stdout":{"type":"string","maxLength":262144},
            "stderr":{"type":"string","maxLength":262144}}),
            &["adapter","analysis","experiment","stdout","stderr"])}), &["id","capture"]),
        edit("set_transient_sampling",json!({
            "id":name,"sampling":{"type":"object","additionalProperties":false,
                "required":["stop_ns","step_ns"],"properties":{
                    "stop_ns":{"type":"integer","minimum":1},
                    "step_ns":{"type":"integer","minimum":1}
                }}
        }), &["id","sampling"]),
        edit("set_ac_decades",json!({
            "id":name,"sweep":{"type":"object","additionalProperties":false,
                "required":["start_mhz","stop_mhz","points_per_decade"],"properties":{
                    "start_mhz":{"type":"integer","minimum":1,"maximum":1000000000000000u64},
                    "stop_mhz":{"type":"integer","minimum":2,"maximum":1000000000000000u64},
                    "points_per_decade":{"type":"integer","minimum":1,"maximum":1000}
                }}
        }), &["id","sweep"]),
        edit("set_dc_sweep",json!({
            "id":name,"sweep":{"type":"object","additionalProperties":false,
                "required":["source","start_uv","stop_uv","step_uv"],"properties":{
                    "source":name,"start_uv":{"type":"integer"},"stop_uv":{"type":"integer"},
                    "step_uv":{"type":"integer","not":{"const":0}}
                }}
        }), &["id","sweep"]),
        edit("set_spice_simulation_exclusion",json!({
            "id":name,"exclusion":{"type":"object","additionalProperties":false,
                "required":["target","target_id","reason"],"properties":{
                    "target":{"enum":["mechanical_hole","controlled_source"]},
                    "target_id":name,"reason":{"type":"string","minLength":1}
                }}
        }), &["id","exclusion"]),
        edit("set_spice_hierarchical_subcircuit",json!({
            "id":name,"instance":{"type":"object","additionalProperties":false,
                "required":["path","binding_id","nets"],"properties":{
                    "path":{"type":"string","pattern":"^root(/[A-Za-z0-9_-]{1,64})+$"},
                    "binding_id":name,"nets":{"type":"array","items":{"type":"string","minLength":1}}
                }}
        }), &["id","instance"]),
        edit("set_spice_controlled_source",json!({
            "id":name,"source":{"type":"object","additionalProperties":false,
                "required":["kind","output","control","gain_coefficient","gain_decimal_exponent"],
                "properties":{
                    "kind":{"enum":["voltage_controlled_voltage","voltage_controlled_current"]},
                    "output":{"type":"object","additionalProperties":false,
                        "required":["positive","negative"],"properties":{
                            "positive":{"type":"string","minLength":1},"negative":{"type":"string","minLength":1}}},
                    "control":{"type":"object","additionalProperties":false,
                        "required":["positive","negative"],"properties":{
                            "positive":{"type":"string","minLength":1},"negative":{"type":"string","minLength":1}}},
                    "gain_coefficient":{"type":"integer"},
                    "gain_decimal_exponent":{"type":"integer","minimum":-30,"maximum":30}
                }}
        }), &["id","source"]),
        edit("set_spice_passive_value",json!({
            "component":name,"value":{"type":"object","additionalProperties":false,
                "required":["kind","coefficient","decimal_exponent"],"properties":{
                    "kind":{"enum":["resistance","capacitance","inductance"]},
                    "coefficient":{"type":"integer","minimum":1},
                    "decimal_exponent":{"type":"integer","minimum":-30,"maximum":30}
                }}
        }), &["component","value"]),
        edit("set_spice_ground_aliases",json!({
            "id":name,"aliases":{"type":"object","additionalProperties":false,
                "required":["nets"],"properties":{"nets":{"type":"array","minItems":1,
                    "uniqueItems":true,"items":{"type":"string","minLength":1}}}}
        }), &["id","aliases"]),
        edit("set_spice_model_redistribution",json!({
            "model_id":name,"redistribution":{"enum":["shareable","restricted"]}
        }), &["model_id","redistribution"]),
        edit("set_spice_include_graph",json!({
            "id":name,"graph":{"type":"object","additionalProperties":false,
                "required":["includes"],"properties":{"includes":{
                    "type":"object","minProperties":1,"propertyNames":name,
                    "additionalProperties":{"type":"array","uniqueItems":true,"items":name}
                }}}
        }), &["id","graph"]),
        edit("set_spice_corner_selection",json!({
            "id":name,"selection":{"type":"object","additionalProperties":false,
                "required":["model_id","corner"],"properties":{
                    "model_id":name,"corner":{"type":"string","minLength":1}
                }}
        }), &["id","selection"]),
        edit("set_spice_subcircuit_binding",json!({
            "id":name,"binding":{"type":"object","additionalProperties":false,
                "required":["model_id","subcircuit","terminals"],"properties":{
                    "model_id":name,"subcircuit":{"type":"string","minLength":1},
                    "terminals":{"type":"array","items":{"type":"string","minLength":1},"uniqueItems":true}
                }}
        }), &["id","binding"]),
        edit("set_spice_local_model_file",json!({
            "id":name,"model":{"type":"object","additionalProperties":false,
                "required":["relative_path"],"properties":{"relative_path":{"type":"string","minLength":1}}}
        }), &["id","model"]),
        edit("define_bus_range",json!({
            "id":name,"prefix":name,
            "first":{"type":"integer","minimum":0,"maximum":65535},
            "last":{"type":"integer","minimum":0,"maximum":65535}
        }), &["id","prefix","first","last"]),
        edit("set_electrical_contract_instance_ports", json!({
            "id":name,"instance":name,"ports":{"type":"array","items":object(json!({
                "port":name,"role":{"enum":["source","destination","bidirectional"]}
            }),&["port"])}
        }), &["id","instance","ports"]),
        edit("set_electrical_contract_power_boundaries",json!({
            "id":name,"boundaries":{"type":"array","items":object(json!({
                "instance":text,"port":name,"from_domain":name,"to_domain":name
            }), &["instance","port","from_domain","to_domain"])}
        }), &["id","boundaries"]),
        edit("set_electrical_contract_ports", json!({
            "id":name,"ports":{"type":"array","items":object(json!({
                "port":name,"role":{"enum":["source","destination","bidirectional"]}
            }),&["port"])}
        }), &["id","ports"]),
        edit("set_electrical_contract_pairs", json!({
            "id":name,"pairs":{"type":"array","maxItems":64,"items":object(json!({"first":name,"second":name}),&["first","second"])}
        }), &["id","pairs"]),
        edit("set_electrical_contract_membership",json!({
            "id":name,"port":name,"membership":object(json!({
                "no_connect":{"type":"array","items":text,"uniqueItems":true},
                "exact":boolean,
                "allow":{"type":"array","items":text,"uniqueItems":true},
                "forbid":{"type":"array","items":text,"uniqueItems":true}
            }),&[])
        }), &["id","port","membership"]),
        edit("set_electrical_contract_source_cardinality",json!({
            "id":name,"port":name,"expected_sources":{"type":"integer","minimum":0,"maximum":u32::MAX}
        }), &["id","port","expected_sources"]),
        edit("set_electrical_contract_aliases",json!({
            "id":name,"aliases":{"type":"array","items":object(json!({"from":name,"to":name}),&["from","to"])}
        }), &["id","aliases"]),
        edit("set_electrical_contract_optional_ports",json!({
            "id":name,"instance":text,"ports":{"type":"array","items":name,"uniqueItems":true}
        }), &["id","instance","ports"]),
        edit("apply_electrical_contract_migration",json!({
            "snapshot_sha256":{"type":"string","pattern":"^[0-9a-f]{64}$"},
            "proposals":{"type":"array","minItems":1,"items":object(json!({
                "id":name,"template":name,"ports":{"type":"array","items":object(json!({
                    "port":name,"role":{"enum":["source","destination","bidirectional"]},
                    "net":name,"source_path":text
                }), &["port","role","net","source_path"])}
            }), &["id","template","ports"])}
        }), &["snapshot_sha256","proposals"]),
        edit("set_electrical_contract_board_exception",json!({
            "contract":name,"id":name,"reason":text,"target":object(json!({
                "port_path":text,"schematic_path":text,"board_path":text
            }), &["port_path","schematic_path","board_path"])
        }), &["contract","id","reason","target"]),
        edit("define_electrical_contract",json!({"id":name,"template":name}), &["id","template"]),
        edit("define_sheet_template",json!({
            "id":name,"name":text,"ports":{"type":"array","items":object(json!({
                "name":name,"net":name,"direction":{"enum":["input","output","bidirectional"]},
                "role":{"enum":["source","destination","bidirectional"]},"supply":boolean,"voltage_domain":name
            }), &["name","net","direction"])}
        }), &["id","name"]),
        edit("set_block_instance_origin",json!({"instance":text,"at":{"anyOf":[point,{"type":"null"}]}}),&["instance"]),
        edit("pin_block_version",json!({
            "id":name,"template":name,"library_revision":library_rev,
            "instance":{"type":"string","pattern":"^root/[A-Za-z0-9_-]{1,64}$"}
        }), &["id","template","library_revision","instance"]),
        edit("apply_block_port_migration",json!({"id":name}), &["id"]),
        edit("set_block_instance_exception",json!({
            "id":name,"exception":object(json!({"instance":text,"local_ref":name,"value":text}),
                &["instance","local_ref","value"])
        }), &["id","exception"]),
        edit("set_block_parameter_migration",json!({
            "id":name,"migration":object(json!({
                "source_template":name,"target_template":name,
                "renames":{"type":"object","propertyNames":name,"additionalProperties":name},
                "overrides":{"type":"object","propertyNames":name,"additionalProperties":{"type":"integer"}}
            }), &["source_template","target_template","renames","overrides"])
        }), &["id","migration"]),
        edit("set_block_port_migration",json!({
            "id":name,"migration":object(json!({
                "parent_template":name,"child":name,"source_template":name,"target_template":name,
                "port_map":{"type":"object","propertyNames":name,"additionalProperties":name}
            }), &["parent_template","child","source_template","target_template","port_map"])
        }), &["id","migration"]),
        edit("set_block_isolation",json!({
            "id":name,"policy":object(json!({
                "first":text,"second":text,
                "shared_ports":{"type":"array","items":name,"uniqueItems":true}
            }), &["first","second","shared_ports"])
        }), &["id","policy"]),
        edit("apply_block_upgrade_batch",json!({"id":name}), &["id"]),
        edit("set_block_upgrade_batch",json!({
            "id":name,"migrations":{"type":"array","minItems":1,"maxItems":512,"uniqueItems":true,"items":name}
        }), &["id","migrations"]),
        edit("set_nested_upgrade_plan",json!({
            "id":name,"targets":{"type":"object","minProperties":1,"propertyNames":{
                "type":"string","pattern":"^root(/[A-Za-z0-9_-]{1,64})+$"
            },"additionalProperties":name}
        }), &["id","targets"]),
        edit("set_nested_block_selection",json!({
            "id":name,"paths":{"type":"array","minItems":1,"uniqueItems":true,
                "items":{"type":"string","pattern":"^root(/[A-Za-z0-9_-]{1,64})+$"}}
        }), &["id","paths"]),
        edit("set_sheet_template_parameters",json!({
            "id":name,
            "parameters":{"type":"object","propertyNames":name,"additionalProperties":object(json!({
                "unit":{"enum":["ohm","milliohm","millivolt","count"]},"default":{"type":"integer"}
            }), &["unit","default"])}
        }), &["id","parameters"]),
        edit("set_sheet_template_children",json!({
            "id":name,
            "children":{"type":"array","items":object(json!({"name":name,"template":name}), &["name","template"])}
        }), &["id","children"]),
        edit("instantiate_sheet_template",json!({
            "path":{"type":"string","pattern":"^root/[A-Za-z0-9_-]{1,64}$"},"template":name
        }), &["path","template"]),
        edit("set_sheet_template_symbols",json!({
            "id":name,"symbols":{"type":"array","items":object(json!({
                "local_ref":name,"part":part,"library_revision":library_rev
            }), &["local_ref","part","library_revision"])}
        }), &["id","symbols"]),
        edit("set_sheet_template_contact_keys",json!({"id":name,"local_ref":name,
            "contacts":{"type":"array","items":object(json!({"pin":name,"key":name,
                "state":{"enum":["active","spare","reserved"]},"group":name,"required":boolean,
                "polarity":name,"equivalence_group":name,"mating_position":{"type":"integer"},
                "mounting_side":{"enum":["front","back"]},"keying":name}), &["pin","key"])}
        }), &["id","local_ref","contacts"]),
        edit("define_harness",json!({"id":name,"source_instance":text,"destination_instance":text,
            "branch_instances":{"type":"array","uniqueItems":true,"items":text},
            "contacts":{"type":"array","minItems":1,"uniqueItems":true,"items":name}}),
            &["id","source_instance","destination_instance","contacts"]),
        edit("set_harness_termination",json!({"id":name,"instance":text,"contact":name,
            "termination":{"enum":["grounded","open","bonded"]}}),
            &["id","instance","contact","termination"]),
        edit("set_harness_variant",json!({"id":name,"variant":name,"assignments":{"type":"array",
            "items":object(json!({"contact":name,"conductor":name}), &["contact","conductor"])} }),
            &["id","variant","assignments"]),
        edit("set_sheet_template_nets",json!({
            "id":name,"nets":{"type":"array","uniqueItems":true,"items":name}
        }), &["id","nets"]),
        edit("set_sheet_template_bindings",json!({
            "id":name,"bindings":{"type":"array","items":object(json!({
                "child":name,"port":name,"parent_net":name
            }), &["child","port","parent_net"])}
        }), &["id","bindings"]),
        edit("set_sheet_template_pins",json!({
            "id":name,"connections":{"type":"array","items":object(json!({"pin":text,"net":name}), &["pin","net"])}
        }), &["id","connections"]),
        edit("set_sheet_template_net_classes",json!({
            "id":name,"rules":{"type":"array","items":object(json!({"net":name,"class":name}), &["net","class"])}
        }), &["id","rules"]),
        edit("project_sheet_templates",json!({}), &[]),
        edit("detach_sheet_template",json!({
            "path":{"type":"string","pattern":"^root/[A-Za-z0-9_-]{1,64}$"}
        }), &["path"]),
        edit("delete_sheet_template_instance",json!({
            "path":{"type":"string","pattern":"^root/[A-Za-z0-9_-]{1,64}$"}
        }), &["path"]),
        edit("rename_sheet_template",json!({"id":name,"name":text}), &["id","name"]),
        edit("add_schematic_sheet",json!({"id":name,"name":text}), &["id","name"]),
        edit("rename_schematic_sheet",json!({"id":name,"name":text}), &["id","name"]),
        edit("set_schematic_sheet_parent",json!({"id":name,"parent":name}), &["id","parent"]),
        edit("delete_schematic_sheet",json!({"id":name}), &["id"]),
        edit("assign_symbol_sheet",json!({"id":name,"sheet":name}), &["id","sheet"]),
        edit("schematic_port",json!({"sheet":name,"name":name,"net":name,
            "direction":{"enum":["input","output","bidirectional"]},"voltage_domain":name}), &["sheet","name","net","direction"]),
        edit("declare_level_shifter",json!({"id":name,"input_pin":name,"output_pin":name,
            "from_domain":name,"to_domain":name}), &["id","input_pin","output_pin","from_domain","to_domain"]),
        edit("bind_schematic_port",json!({"child_sheet":name,"port_name":name}), &["child_sheet","port_name"]),
        edit("unbind_schematic_port",json!({"child_sheet":name,"port_name":name}), &["child_sheet","port_name"]),
        edit("delete_schematic_port",json!({"sheet":name,"name":name}), &["sheet","name"]),
        edit("set_mating_clearance",json!({"id":name,"component":name,
            "min":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
            "max":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3}}),
            &["id","component","min","max"]),
        edit("set_mating_approach",json!({"id":name,"clearance":name,
            "offsets_mm":{"type":"array","minItems":1,"maxItems":64,
                "items":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3}}}),
            &["id","clearance","offsets_mm"]),
        edit("remove_mating_clearance",json!({"id":name}),&["id"]),
        edit("set_fabrication_instruction",json!({"id":name,"edge_id":name,"from":point,"to":point,
            "instruction":{"type":"string","minLength":1,"maxLength":2000}}),
            &["id","edge_id","from","to","instruction"]),
        edit("set_height_region",json!({"id":name,"side":side,"min":point,"max":point,"max_height_mm":dimension}),
            &["id","side","min","max","max_height_mm"]),
        edit("set_enclosure_envelope",json!({"id":name,"datum":name,"polygon":{"type":"array","minItems":3,"maxItems":128,"items":point},"enabled":{"type":"boolean","default":true},
            "min":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
            "max":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3}}),
            &["id","datum","min","max"]),
        edit("set_mounting_feature",json!({"id":name,"datum":name,
            "kind":{"enum":["standoff","threaded_insert","screw_head"]},
            "at":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
            "diameter_mm":dimension,"height_mm":dimension}),
            &["id","datum","kind","at","diameter_mm","height_mm"]),
        edit("set_cable_approach",json!({"id":name,"datum":name,
            "start":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
            "end":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
            "width_mm":dimension,"height_mm":dimension}),
            &["id","datum","start","end","width_mm","height_mm"]),
        edit("set_directional_clearance",json!({"id":name,"enclosure":name,
            "direction":{"enum":["positive_x","negative_x","positive_y","negative_y"]},
            "board_tolerance_mm":{"type":"number","minimum":0},"enclosure_tolerance_mm":{"type":"number","minimum":0}}),
            &["id","enclosure","direction","board_tolerance_mm","enclosure_tolerance_mm"]),
        edit("remove_height_region",json!({"id":name}), &["id"]),
        edit("schematic_power_flag",json!({"net":name,"enabled":boolean}), &["net","enabled"]),
        edit("define_symbol",json!({"id":name,"name":text,"pins":{"type":"array","items":symbol_pin}}), &["id","name","pins"]),
        edit("move_symbol",json!({"id":name,"at":sheet_point,"rotation":rotation}), &["id"]),
        edit("set_schematic_pin_label",json!({"pin":text,"label":{"anyOf":[text,{"type":"null"}]}}), &["pin"]),
        edit("move_label",json!({"pin":text,"at":{"anyOf":[sheet_point,{"type":"null"}]}}), &["pin"]),
        edit("no_connect",json!({"pin":text,"marked":boolean}), &["pin","marked"]),
        edit("rename_component_reference",json!({"from":name,"to":name}), &["from","to"]),
        edit("waive_erc_finding",json!({"code":text,"endpoint":text,"reason":text,"scope":name}), &["code","endpoint","reason"]),
        edit("inner_track",json!({"id":name,"net":net_name,"layer":name,"from":point,"to":point,"width":dimension}),
            &["id","net","layer","from","to","width"]),
        edit("inner_arc_track",json!({"id":name,"net":net_name,"layer":name,"from":point,"mid":point,"to":point,"width":dimension}),
            &["id","net","layer","from","mid","to","width"]),
        edit("arc_track",json!({"id":name,"net":net_name,"side":side,"from":point,"mid":point,"to":point,"width":dimension}),
            &["id","net","side","from","mid","to","width"]),
        edit("join_tracks",json!({"tracks":{"type":"array","minItems":2,"maxItems":2,"uniqueItems":true,"items":name}}), &["tracks"]),
        edit("drag_track_corner",json!({
            "tracks":{"type":"array","minItems":2,"maxItems":2,"uniqueItems":true,"items":name},"at":point
        }), &["tracks","at"]),
        edit("detour_track",json!({"track":name,
            "new_ids":{"type":"array","minItems":2,"maxItems":2,"uniqueItems":true,"items":name},
            "bends":{"type":"array","minItems":2,"maxItems":2,"items":point}
        }), &["track","new_ids","bends"]),
        edit("fillet_track_corner",json!({
            "tracks":{"type":"array","minItems":2,"maxItems":2,"uniqueItems":true,"items":name},
            "new_id":name,"radius_mm":dimension
        }), &["tracks","new_id","radius_mm"]),
        edit("connector_escape",json!({"net":net_name,"corridor":name,"start_pad":text,"neighbor_pad":text,
            "trace_ids":{"type":"array","items":name,"minItems":2,"maxItems":2,"uniqueItems":true},
            "points":{"type":"array","items":point,"minItems":3,"maxItems":3},"width_mm":dimension}),
            &["net","corridor","start_pad","neighbor_pad","trace_ids","points","width_mm"]),
        edit("shove_track",json!({"track":name,"axis":{"enum":["x","y"]},
            "coordinate_mm":{"type":"number"},"displacement_budget_mm":dimension}),
            &["track","axis","coordinate_mm","displacement_budget_mm"]),
        edit("slide_track",json!({"track":name,"offset_mm":{"type":"number"}}), &["track","offset_mm"]),
        edit("taper_track",json!({"track":name,"end_width_mm":dimension}), &["track","end_width_mm"]),
        edit("lock_track_chain",json!({"track":name,"at":point}), &["track","at"]),
        edit("trim_track_tail",json!({"track":name,"from":point}), &["track","from"]),
        edit("split_track",json!({"track":name,"new_id":name,"at":point,
            "first_width_mm":dimension,"second_width_mm":dimension}), &["track","new_id","at"]),
        edit("track",json!({"id":name,"net":net_name,"side":side,"from":point,"to":point,"width":dimension}),
            &["id","net","side","from","to","width"]),
        edit("silk_line",json!({"id":text,"side":side,"from":point,"to":point,"width":dimension,
            "replace":{"type":"boolean","default":false}}),
            &["id","side","from","to","width"]),
        edit("silk_text",json!({"id":name,"text":{"type":"string","pattern":"^[ -~]+$","minLength":1,
            "maxLength":crate::silk::MAX_TEXT_BYTES},"at":point,"side":side,"rotation":component_rotation,
            "height":{"type":"number","exclusiveMinimum":0,"maximum":crate::silk::MAX_HEIGHT_MM},
            "width":dimension,"align":{"enum":["left","center","right"],"default":"left"},"reference":name}),
            &["id","text","at","side","rotation","height","width"]),
        edit("delete_silk",json!({"id":text}), &["id"]),
        edit("generate_silk_refs",json!({}), &[]),
        edit("add_rounded_cutout",json!({"center":point,"width":dimension,"length":dimension,"rotation":{"type":"number"}}), &["center","width"]),
        edit("board_slot",json!({"id":name,"slot":slot}), &["id","slot"]),
        edit("hole",json!({"id":name,"at":point,"diameter":dimension,"drill_offset":point}), &["id","at","diameter"]),
        edit("set_via_span",json!({"id":name,
            "span":{"anyOf":[object(json!({"from":name,"to":name}), &["from","to"]),{"type":"null"}]}
        }), &["id"]),
        edit("move_via",json!({"id":name,"at":point}), &["id","at"]),
        edit("via",json!({"id":name,"net":net_name,"at":point,"diameter":dimension,"drill":dimension,
            "span":object(json!({"from":name,"to":name}), &["from", "to"])}),
            &["id","net","at","diameter","drill"])
    ];
    let edits = edit_registry(edit_shapes);

    let completion_edits = edits["items"]["oneOf"]
        .as_array()
        .expect("edit alternatives")
        .iter()
        .filter(|entry| matches!(edit_name(entry), "track" | "inner_track" | "via"))
        .collect::<Vec<_>>();
    let panel = object(
        json!({"preview":boolean,"rows":{"type":"integer","minimum":1,"maximum":32},
        "columns":{"type":"integer","minimum":1,"maximum":32},"gap_mm":point,"maximum_size_mm":point,"silk_labels":boolean,"rail_mm":{"type":"number","minimum":0},"route_width_mm":dimension,
        "mouse_bites":object(json!({"diameter_mm":dimension,"pitch_mm":dimension,
            "minimum_web_mm":dimension,"end_margin_mm":dimension}), &["diameter_mm","pitch_mm","minimum_web_mm","end_margin_mm"]),"tabs":{"type":"array","items":object(json!({"instance":name,"edge":{"enum":["top","right","bottom","left"]},"center_mm":dimension,"width_mm":dimension}), &["instance","edge","center_mm","width_mm"])},"tooling_holes":{"type":"array","items":object(json!({"at_mm":point,"diameter_mm":dimension}), &["at_mm","diameter_mm"])},"fiducials":{"type":"array","items":object(json!({"at_mm":point,"diameter_mm":dimension}), &["at_mm","diameter_mm"])},"keepaway_regions":{"type":"array","items":object(json!({"name":name,"role":{"enum":["outline","copper","assembly","tooling"]},"min_mm":point,"max_mm":point}), &["name","min_mm","max_mm"])}}),
        &["rows", "columns"],
    );
    let placement_trials = object(
        json!({"group":name,"step_mm":dimension,
        "radius_steps":{"type":"integer","minimum":1,"maximum":4}}),
        &["group", "step_mm", "radius_steps"],
    );
    let page = object(
        json!({"limit":{"type":"integer","minimum":1,"maximum":200},
        "cursor":{"type":"string","maxLength":128,
            "description":"Opaque next_cursor from the same inspection schema, view, and revision."}}),
        &[],
    );
    let mut selected = object(
        json!({"revision":revision,"variant":name,"bundle":text,"other_bundle":text,"panel":panel,"placement_trials":placement_trials,"page":page,"estimate_bytes":boolean,"relative_reports":boolean,"inline_bytes":{"type":"integer","minimum":256,"maximum":1048576},"fields":{"type":"array","minItems":1,"maxItems":10,"items":text},"alternative_profile":{"enum":["prototype"]},"stackup_against":revision,"plane_continuity":object(json!({"pour":name,"layer":name,"net":name,"terminals":{"type":"array","minItems":2,"uniqueItems":true,"items":name}}), &["pour","layer","net","terminals"]),"signoff_checks":{"type":"array","items":{"type":"object","properties":{"name":text,"status":{"enum":["pending","accepted","superseded"]},"evidence_path":text},"required":["name","status","evidence_path"],"additionalProperties":false}},"requests":{"type":"array","minItems":1,"maxItems":crate::engine::MAX_BATCH_INSPECTIONS,"items":{"type":"object","properties":{"view":{"enum":["stackup","net_membership"]},"net":name,"key":text},"required":["view"]}},
            "view":{"enum":["batch","net_membership","board","components","drc_findings","schematic","electrical_contracts","electrical_contract_migration","sheet_templates","erc","silkscreen","rules","pour","route_via_candidates","route_transcript","route_checkpoint","route_completion","route_waypoint","route_rip_up","route_escape","route_shove","route_neighbors","route_pick","route_chain","pair_tuning","ratsnest","placement","group_transform","measured_layout","layout_baseline","footprint_upgrade","footprint_paint_compare","pin_remap","footprint_drawing","placement_trials","auto_place","compare","copper","pads","profile","assembly","stencil","stencil_compare","fabrication_bundle","fabrication_instructions","panel","stackup","plane_continuity","reference_overlay","dfm","dfm_compare","mechanical","operations","capability_diff","schema_change_summary","signoff"]},
            "sheet":name,"harness":name,
            "layout_baseline":name,
            "measured_layout":{"oneOf":[
                object(json!({"kind":{"const":"align_pads"},"anchor":text,"target":text,"axis":{"enum":["x","y"]},
                    "tolerance":object(json!({"unit":{"enum":["mm","mil"]},"value":{"type":"number","exclusiveMinimum":0}}), &["unit","value"])
                }), &["kind","anchor","target","axis","tolerance"]),
                object(json!({"kind":{"const":"align_centers"},"footprints":{"type":"array","minItems":2,"maxItems":128,"uniqueItems":true,"items":name},
                    "axis":{"enum":["x","y"]},"coordinate":object(json!({"unit":{"enum":["mm","mil"]},"value":{"type":"number"}}), &["unit","value"])
                }), &["kind","footprints","axis","coordinate"]),
                object(json!({"kind":{"const":"snap_position"},"footprint":name,
                    "requested":{"oneOf":[point,object(json!({"unit":{"enum":["mm","mil"]},"value":point}), &["unit","value"])]},
                    "grid":object(json!({"unit":{"enum":["mm","mil"]},"value":{"type":"number","exclusiveMinimum":0}}), &["unit","value"])
                }), &["kind","footprint","requested","grid"])
            ]},
            "group_transform":object(json!({
                "selection":{"type":"array","items":name,"minItems":2,"maxItems":512,"uniqueItems":true},
                "id":name,"displacement":{"oneOf":[point,object(json!({"unit":{"enum":["mm","mil"]},"value":point}), &["unit","value"])]}
            }), &["id","displacement"]),
            "rules_evidence":boolean,
            "layout_review_evidence":boolean,
            "placement_limits":object(json!({
                "length_group":object(json!({"id":name,"members":{"type":"array","minItems":2,"maxItems":128,"uniqueItems":true,"items":name},
                    "maximum_spread":object(json!({"unit":{"enum":["mm","mil"]},"value":{"type":"number","exclusiveMinimum":0}}), &["unit","value"])
                }), &["id","members","maximum_spread"]),
                "differential_pair":name,
                "edge_clearance":object(json!({"unit":{"enum":["mm","mil"]},"value":{"type":"number","exclusiveMinimum":0}}), &["unit","value"]),
                "spacing":object(json!({"other":name,"minimum":object(json!({"unit":{"enum":["mm","mil"]},"value":{"type":"number","exclusiveMinimum":0}}), &["unit","value"])}), &["other","minimum"]),
                "region":object(json!({"id":name,
                "min":{"oneOf":[point,object(json!({"unit":{"enum":["mm","mil"]},"value":point}), &["unit","value"])]},
                "max":{"oneOf":[point,object(json!({"unit":{"enum":["mm","mil"]},"value":point}), &["unit","value"])]}
            }), &["id","min","max"])}), &[]),
            "preview_route_endpoints":boolean,
            "net":name,"movement":object(movement, &["id","at","rotation","side"]),
            "against":revision,"copper_diff":text,"silk_diff":{"enum":["top","bottom"]},"schematic_diff":boolean,
            "preview_symbol_role":object(json!({"reference":name,"pin":name,"role":{"enum":["unknown","passive","input","output","bidirectional","open_drain","tri_state","tri_state_disabled","level_shift_input","level_shift_output","pull_up","pull_down","enable_input","power_in","power_out","no_connect"]}}), &["reference","pin","role"]),
            "mating_connector_preview":object(json!({"source_instance":name,"destination_instance":name,
                "required_contacts":{"type":"array","items":name}}), &["source_instance","destination_instance"]),
            "footprint_upgrade_preview":object(json!({"part":name,"candidate_revision":{"type":"integer","minimum":1,"maximum":u32::MAX}}), &["part"]),
            "footprint_paint_comparison":object(json!({"part":name,"base_revision":{"type":"integer","minimum":1,"maximum":u32::MAX},"candidate_revision":{"type":"integer","minimum":1,"maximum":u32::MAX}}), &["part","base_revision","candidate_revision"]),
            "pin_remap_preview":object(json!({"reference":name,"candidate_revision":{"type":"integer","minimum":1,"maximum":u32::MAX},"pad_remap":{"type":"object","minProperties":1,"additionalProperties":name},
                "pin_aliases":{"type":"object","minProperties":1,"additionalProperties":text}}), &["reference","candidate_revision"]),
            "footprint_drawing":object(json!({"part":name,"revision":{"type":"integer","minimum":1,"maximum":u32::MAX}}), &["part","revision"]),
            "trial_route":boolean,"search_nodes":{"type":"integer","minimum":1,"maximum":crate::router::SEARCH_LIMIT},
            "gerber_replay":object(json!({"pour":name,
                "gerber":{"type":"string","maxLength":1048576,"description":"Optional explicit dark 4.6 metric linear region data."}}), &["pour"]),
            "fabrication_evidence":{"type":"boolean","description":"Package the observed fabrication bundle and selected project revision for local replay."},
            "frame_attestation":object(json!({"datum":name,"pad":text,"placement":name}),
                &["datum","pad","placement"]),
            "assembly_variant_evidence":{"type":"boolean","description":"Archive a selected assembly variant and its source revision lineage for local replay."},
            "instruction_evidence":{"type":"boolean","description":"Archive the reviewed fabrication instructions and native outline for local replay."},
            "neck_width_pour":name,
            "pour_evidence":{"type":"boolean","description":"Export the resolved pour report with a portable native snapshot and replay request."},
            "route_evidence":boolean,
            "route_via_candidates":object(json!({"net":net_name,"at":point,
                "candidates":{"type":"array","minItems":1,"maxItems":32,"items":object(json!({"from":name,"to":name}), &["from","to"])}
            }), &["net","at","candidates"]),
            "route_transcript":{"type":"string","description":"Route a named net with --transcript-seed and --trace-bytes on an isolated revision."},
            "route_checkpoint":text,
            "route_completion":object(json!({"net":net_name,
                "candidates":{"type":"array","minItems":1,"maxItems":8,"items":object(json!({
                    "id":name,"edits":{"type":"array","minItems":1,"maxItems":64,"items":{"oneOf":completion_edits}}
                }), &["id","edits"])}}), &["net","candidates"]),
            "route_waypoint":text,
            "route_rip_up":text,
            "route_escape":object(json!({"net":net_name,"corridor":name,"start_pad":text,"neighbor_pad":text,
                "trace_ids":{"type":"array","items":name,"minItems":2,"maxItems":2,"uniqueItems":true},
                "points":{"type":"array","items":point,"minItems":3,"maxItems":3},"width_mm":dimension}),
                &["net","corridor","start_pad","neighbor_pad","trace_ids","points","width_mm"]),
            "route_shove":object(json!({"track":name,"axis":{"enum":["x","y"]},
                "coordinate_mm":{"type":"number"},"displacement_budget_mm":dimension}),
                &["track","axis","coordinate_mm","displacement_budget_mm"]),
            "track_point":object(json!({"track":name,"at":point}), &["track","at"]),
            "pair_tuning":object(json!({"pair":name,"max_added_mm":{"type":"number","minimum":0},
                "search_nodes":{"type":"integer","minimum":1,"maximum":crate::router::SEARCH_LIMIT}}), &["pair","max_added_mm"]),
            "ownership":object(json!({"at":point,"layer":name}), &["at","layer"]),
            "priority_swap":{"type":"array","minItems":2,"maxItems":2,"uniqueItems":true,"items":name},
            "opening_width_um":{"type":"integer","minimum":1,"maximum":crate::model::LIMIT,
                "description":"With the pour view, preview neck opening at this width in micrometers."},
            "minimum_region_area_um2":{"type":"integer","minimum":1,
                "description":"With the pour view, preview connected regions smaller than this area in square micrometers."},
            "rule_point":{"type":"array","prefixItems":[{"type":"number"},{"type":"number"}],
                "minItems":2,"maxItems":2,"description":"With the rules view, resolve regional clearance at this board point in millimeters."},
            "drc_gate":object(json!({
                "advisory_codes":{"type":"array","items":name,"uniqueItems":true},
                "excluded_codes":{"type":"array","items":name,"uniqueItems":true}
            }), &[]),
            "drc_dependencies":object(json!({"component":name,"zone":name,"edge_pad":text}), &["component","zone","edge_pad"]),
            "clearance_witness":object(json!({"first":text,"second":text,"layer":name}), &["first","second","layer"]),
            "rule_layer":name,"rule_class":name,"rule_net":net_name,"rule_trace":name,"rule_via":name,
            "router_grid":object(json!({"origin_mm":point,"tile_mm":{"type":"number","minimum":0.1,"maximum":100},
                "columns":{"type":"integer","minimum":1,"maximum":1024},"rows":{"type":"integer","minimum":1,"maximum":1024}}),
                &["origin_mm","tile_mm","columns","rows"]),
            "max_placements":{"type":"integer","minimum":1,"maximum":32,"default":8},
            "sides":{"type":"array","items":side,"minItems":1,"uniqueItems":true},
            "rotations":{"type":"array","items":component_rotation,"minItems":1,"uniqueItems":true},
            "before":{"type":"object","description":"Earlier local capability snapshot for capability_diff."},
            "after":{"type":"object","description":"Later local capability snapshot for capability_diff."},
            "relative_reports":{"type":"boolean","description":"Include a relocatable report_ref when the report is under the project directory."},
            "operation_id":text,
            "topic":{"type":"string","description":"See quickstart."}}),
        &[],
    );
    selected["properties"]["fabrication_review_receipt"] = json!({
        "type":"object","additionalProperties":false,
        "description":"Bind a local fabrication review decision to this observed member set and manifest.",
        "required":["decision","manifest_sha256","members"],
        "properties":{"decision":{"enum":["pending","accepted","superseded"]},
            "manifest_sha256":{"type":"string"},"members":{"type":"object","additionalProperties":{"type":"string"}},
            "declared_roles":{"type":"array","items":{"type":"string"},"uniqueItems":true}}
    });
    selected["properties"]["verify_fabrication_publication"] = json!({"type":"boolean",
        "description":"Verify this fabrication archive against the receipt in its publication directory."});
    selected["properties"]["fabrication_comparison_evidence"] = json!({"type":"boolean",
        "description":"Archive both compared fabrication bundles and their recorded outcome for offline replay."});
    selected["properties"]["footprint_upgrade_evidence"] = json!({"type":"boolean",
        "description":"Archive a footprint upgrade preview and its local catalog revisions for offline replay."});
    selected["properties"]["pin_remap_evidence"] = json!({"type":"boolean",
        "description":"Archive the pin remap preview and both native footprint revisions for replay."});
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("footprint_review"));
    selected["properties"]["footprint_review_profile"] = object(
        json!({"require_courtyard":boolean,"require_pin_names":boolean}),
        &["require_courtyard", "require_pin_names"],
    );
    selected["properties"]["footprint_review_evidence"] = json!({"type":"boolean",
        "description":"Archive the selected footprint review profile and its native inputs for replay."});
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("interchange_capabilities"));
    selected["properties"]["interchange_capabilities"] = object(
        json!({
            "profile":{"enum":["whole_board","footprint_only"]},"local_footprint":text,"evidence":boolean
        }),
        &["profile"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("interchange_local_geometry"));
    selected["properties"]["interchange_local_geometry"] = object(
        json!({"before":name,"after":name,"evidence":boolean}),
        &["before", "after"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("interchange_board_import"));
    selected["properties"]["interchange_board_import"] =
        object(json!({"path":text,"options":{"type":"object"}}), &["path"]);
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("interchange_netlist_crosscheck"));
    selected["properties"]["interchange_netlist_crosscheck"] = object(
        json!({"path":text,"source_file":text,"evidence":boolean}),
        &["path"],
    );
    selected["properties"]["connector_sweep"] = object(
        json!({"path":name,"reverse":boolean,"evidence":boolean}),
        &["path"],
    );
    selected["properties"]["fastener_access"] = object(
        json!({"feature":name,"evidence":boolean,"width_mm":{"type":"number","exclusiveMinimum":0},
            "travel_mm":{"type":"number","exclusiveMinimum":0},
            "poses":{"type":"object","minProperties":1,"maxProperties":64,"additionalProperties":point}}),
        &["feature", "width_mm", "travel_mm", "poses"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("service_removal"));
    selected["properties"]["service_removal"] = object(
        json!({"sequence":name,"evidence":boolean,"order":{"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,"items":name}}),
        &["sequence", "order"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("datum_trace"));
    selected["properties"]["datum_trace"] = object(
        json!({"source":name,"destination":name,"at_mm":point,"evidence":boolean,
            "tolerance_um":{"type":"integer","minimum":0,"maximum":4294967295_u64}}),
        &["source", "destination", "at_mm", "tolerance_um"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("directional_clearance"));
    selected["properties"]["directional_clearance"] =
        object(json!({"id":name,"evidence":boolean}), &["id"]);
    selected["properties"]["cable_access"] =
        object(json!({"approach":name,"evidence":boolean}), &["approach"]);
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("enclosure_review"));
    selected["properties"]["enclosure_review"] = object(
        json!({"approach":name,"evidence":boolean,"proposed":object(json!({"id":name,"datum":name,
            "min":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
            "max":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
            "polygon":{"type":"array","minItems":3,"maxItems":128,"items":point},"enabled":boolean}),
            &["id","datum","min","max"])}),
        &["approach", "proposed"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("simulator_capabilities"));
    selected["properties"]["simulator_capabilities"] = object(
        json!({"adapter":name,"evidence":boolean,"experiment":name,"analysis":{"enum":["dc","transient","ac"]}}),
        &["adapter", "experiment", "analysis"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("spice_directives"));
    selected["properties"]["spice_directives"] =
        object(json!({"source":name,"evidence":boolean}), &["source"]);
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("simulator_capture"));
    selected["properties"]["simulator_capture"] =
        object(json!({"id":name,"evidence":boolean}), &["id"]);
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("simulation_input_identity"));
    selected["properties"]["simulation_input_identity"] =
        object(json!({"source":name,"evidence":boolean}), &["source"]);
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("simulator_receipt"));
    selected["properties"]["simulator_receipt"] = object(
        json!({"receipt":{"type":"object"},"evidence":boolean}),
        &["receipt"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("simulation_waveform"));
    selected["properties"]["simulation_waveform"] = object(
        json!({"id":name,"evidence":boolean,"duplicate_time_policy":{"enum":["reject","keep_first","keep_last"]}}),
        &["id"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("simulation_tolerance"));
    selected["properties"]["simulation_tolerance"] = object(
        json!({"trace":name,"evidence":boolean,"expected_uv":{"type":"integer"},
            "relative_ppm":{"type":"integer","minimum":0,"maximum":1000000},
            "absolute_uv":{"type":"integer","minimum":0}}),
        &["trace", "expected_uv", "relative_ppm", "absolute_uv"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("calibration_profile"));
    selected["properties"]["calibration_profile"] = object(
        json!({"id":name,"against":{"type":"integer","minimum":0},"evidence":boolean}),
        &["id"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("calibration_reference"));
    selected["properties"]["calibration_reference"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("calibration_uncertainty"));
    selected["properties"]["calibration_uncertainty"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("calibration_channel_mapping"));
    selected["properties"]["calibration_channel_mapping"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("calibration_applicability"));
    selected["properties"]["calibration_applicability"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("measurement_readings"));
    selected["properties"]["measurement_readings"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("measurement_keys"));
    selected["properties"]["measurement_keys"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("measurement_batch"));
    selected["properties"]["measurement_batch"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("genealogy_reel_edges"));
    selected["properties"]["genealogy_reel_edges"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("genealogy_placement_history"));
    selected["properties"]["genealogy_placement_history"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("genealogy_hold_scope"));
    selected["properties"]["genealogy_hold_scope"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("genealogy_hold_timeline"));
    selected["properties"]["genealogy_hold_timeline"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("genealogy_release_evidence"));
    selected["properties"]["genealogy_release_evidence"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("procurement_demand"));
    selected["properties"]["procurement_demand"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("procurement_stock"));
    selected["properties"]["procurement_stock"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("procurement_lead_time"));
    selected["properties"]["procurement_lead_time"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("procurement_bid_ranking"));
    selected["properties"]["procurement_bid_ranking"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("procurement_pack_plan"));
    selected["properties"]["procurement_pack_plan"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("service_case_link"));
    selected["properties"]["service_case_link"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("service_symptom_review"));
    selected["properties"]["service_symptom_review"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("service_evidence_freshness"));
    selected["properties"]["service_evidence_freshness"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("service_disposition_review"));
    selected["properties"]["service_disposition_review"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("service_review_decision"));
    selected["properties"]["service_review_decision"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("reliability_cohort_selection"));
    selected["properties"]["reliability_cohort_selection"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("reliability_exposure_intervals"));
    selected["properties"]["reliability_exposure_intervals"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("reliability_rate_estimate"));
    selected["properties"]["reliability_rate_estimate"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("reliability_confidence_bound"));
    selected["properties"]["reliability_confidence_bound"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("reliability_stratified_comparison"));
    selected["properties"]["reliability_stratified_comparison"] =
        selected["properties"]["calibration_profile"].clone();
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("offline_manifest"));
    selected["properties"]["offline_manifest"] = object(
        json!({"id":name,"against":revision,"evidence":boolean}),
        &["id"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("offline_note_merge"));
    selected["properties"]["offline_note_merge"] = object(
        json!({"id":name,"against":revision,"evidence":boolean}),
        &["id"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("offline_portable_links"));
    selected["properties"]["offline_portable_links"] = object(
        json!({"id":name,"against":revision,"evidence":boolean}),
        &["id"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("accessible_review"));
    selected["properties"]["accessible_review"] = object(
        json!({"id":name,"against":revision,"browser_capture":{
            "type":"object","required":["schema","sha256","actions","observations","dom","state","accessibilityTree"],
            "properties":{"schema":{"const":1},"sha256":{"type":"string","pattern":"^[0-9a-f]{64}$"},
                "actions":{"type":"array","maxItems":20},"observations":{"type":"array","maxItems":20},
                "dom":{"type":"object"},"state":{"type":"object"},"accessibilityTree":{"type":"array","maxItems":4096}}
        }}),
        &["id"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("scale_object_reads"));
    selected["properties"]["scale_object_reads"] = object(
        json!({"ids":{"type":"array","minItems":1,"maxItems":4096,"items":name},
        "maximum_reads":{"type":"integer","minimum":1,"maximum":4096}}),
        &["ids", "maximum_reads"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("scale_history_replay"));
    selected["properties"]["scale_history_replay"] = object(
        json!({
        "maximum_revision_records":{"type":"integer","minimum":1,"maximum":1000},
        "maximum_object_records":{"type":"integer","minimum":1,"maximum":100000}}),
        &["maximum_revision_records", "maximum_object_records"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("source_links"));
    selected["properties"]["source_links"] = object(
        json!({"ids":{"type":"array","minItems":1,"maxItems":64,"items":name}}),
        &["ids"],
    );
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("drc_summary"));
    selected["properties"]["view"]["enum"]
        .as_array_mut()
        .expect("inspection view choices")
        .push(json!("enclosure_fit"));
    selected["properties"]["enclosure_fit"] = object(
        json!({"datum":name,"endpoint":text}),
        &["datum", "endpoint"],
    );
    let mut find = object(
        json!({"query":text,
                "queries":{"type":"array","items":text,"minItems":1,"maxItems":crate::parts::MAX_QUERIES},
                "limit":{"type":"integer","minimum":1,"maximum":crate::parts::MAX_RESULTS,"default":crate::parts::DEFAULT_RESULTS},
                "pins":boolean,"source":boolean,"assets":boolean,"exact":boolean,"active_only":boolean,
                "package":text,"electrical":electrical,"minimum_ratings":{"type":"object","additionalProperties":{"type":"object","properties":{"value":{"type":"integer"},"unit":text},"required":["value","unit"],"additionalProperties":false},"maxProperties":32},"verification":verification}),
        &[],
    );
    find["not"] = json!({"required":["query","queries"]});
    let export_input = object(
        json!({"revision":revision,"publish_directory":text,"assembly_archive":text,"workflow_directory":text,
                "publication_members":{"type":"array","items":text},"replace_publication":boolean,"kicad_version":{"enum":["legacy","modern"]},"panel":panel, "format":{"enum":["preview","fab","panel","schematic","schematic_hierarchy","schematic_print","electrical_contracts","electrical_contract_evidence","svg","mask","paste","glb","mechanical_glb","stackup_svg","insertion","polarity","stl","obj","3mf","kicad_pcb","kicad_footprints"],"default":"preview"},"board_only":{"type":"boolean"},"side":side,"inner_layer":name,"uncoupled_pair":name,"ratsnest":boolean,
                "variant":name,"stencil":boolean,"member_digests":boolean,"issue_ledger":boolean,"verification_report":boolean,"release":boolean,
            "sheet":name,
            "render":{"type":"object","description":"GLB render scene. See visual-exports.md.","properties":{
                    "preset":{"enum":["draft","standard","high"]},"view":{"enum":["isometric","top","bottom","front","rear","low","connector","macro","substrate","copper"]},
                    "solder_mask":{"type":"string"},"surface_finish":{"enum":["enig","hasl"]},
                    "board_thickness_mm":{"type":"number"},"copper_thickness_um":{"type":"number"},"width":{"type":"integer"},"height":{"type":"integer"},"transparent":boolean},
                    "additionalProperties":false}}),
        &[],
    );
    let annotation = object(
        json!({"title":text,"note":text,"tags":{"type":"array","items":text}}),
        &[],
    );
    let tx_input = object(
        json!({"action":{"enum":["status","format","compatibility_preview","conversion_preview","history","metadata","descendants","snapshot_identity","approve_clearance_waiver","bus_sparse_members","configuration_pin","firmware_signal_polarity","rail_settling","power_duty_profile","battery_standby_drain","dc_parallel_group","dc_fixed_current","thermal_ambient","spice_subcircuit","spice_passive_value","experiment_ac_decades","waveform_crossing","correlated_tolerance","clock_divider_chain","channel_package_skew","flex_layer_availability","fold_pose","hdi_laser_drill","coupon_impedance_witness","boundary_scan_chain","flying_probe_lift","calibration_expiry",
"line_nozzle_compatibility",
"printing_paste_volume",
"power_redesign_rehearsal","native_run_coverage",
"review_pseudonyms","search_resistance_query","reliability_cycle_exposure","failure_mode_catalog","service_symptom_tree","repair_tool_access","sourcing_quantity_price_breaks","inventory_stock_reservation",
"lots_reel_split",
"xray_view_angle",
"aoi_polarity_region",
"reflow_ramp_rate",
"functional_stimulus_limit",
"fixture_spring_travel","probe_tip_clearance","panel_serial_mapping","block_parameter_migration","block_parameters","block_ports","approval_quorum","trace_replacement","pin_reconnect","branch_origins","change_request_affected_objects","annotation","annotate","merge_annotation","audit","pending","recover_pending","storage","snapshot","lineage","prune_preview","retention_preview","compact_copy","compact","backup","history_bundle","bundle_history","compare_history","verify_backup","restore_backup","restore_publication","deduplicate","convert_minimum","checkpoint","restore","undo"]},
                "waiver":object(json!({"id":name,"source_revision":revision,"pad":text,"other":text,"reviewer_note":text}),
                    &["id","source_revision","pad","other","reviewer_note"]),
                "revision":revision,"name":name,"path":text,"candidate":text,"source":text,"destination":text,"cache":boolean,"other":text,"format":{"type":"integer","minimum":1},"publications":{"type":"array","items":text},"board_id":name,"request_key":name,"match_id":name,"package_id":name,"template_id":name,"instance":text,"migration_id":name,"bus_id":name,"device":name,"pin":name,"map_id":name,"signal":name,"sequence_id":name,"budget_id":name,"duty_profile_id":name,"battery_id":name,"network_id":name,"group_id":name,"study_id":name,"scenario_id":name,"binding_id":name,"component":name,"sweep_id":name,"crossing_id":name,"variation_id":name,"chain_id":name,"region_id":name,"record_id":name,"evidence_id":name,"targets":{"type":"array","minItems":1,"items":name},"availability_id":name,"pose_id":name,"drill_id":name,"witness_id":name,"check_id":name,"limit_id":name,"compatibility_id":name,"estimate_id":name,"ramp_limit_id":name,"reservation_id":name,"split_id":name,"view_angle_id":name,"polarity_id":name,"mapping_id":name,"annotation":annotation,"base":{"anyOf":[annotation,{"type":"null"}]}}),
        &["action"],
    );
    let expected_revision = object(
        json!({"revision":{"type":"integer","minimum":0,"description":"Expected current project revision. A stale revision cannot save the edit."}}),
        &["revision"],
    )["properties"]["revision"].clone();
    json!({"tools":[
        {"name":"find", "effectCategories":["read"], "description":"Search parts.",
            "inputSchema":find},
        {"name":"apply", "effectCategories":["read","mutate"], "description":"Apply edits, routes, or initial placement; supports dry-run.",
            "inputSchema":object(json!({"revision":expected_revision,"edits":edits,"dry_run":boolean,"fingerprint":{"type":"string","pattern":"^[0-9a-f]{64}$"},
                "auto_place":{"anyOf":[{"type":"integer","minimum":1,"maximum":32},
                    object(json!({"max_placements":{"type":"integer","minimum":1,"maximum":32,"default":8},
                        "sides":{"type":"array","items":side,"minItems":1,"uniqueItems":true},
                        "rotations":{"type":"array","items":component_rotation,"minItems":1,"uniqueItems":true}}), &[])]},
                "route":{"type":"string",
                "description":"route [NET [through X,Y]] | route pair ID [--coupled] | reroute NET [NET ...] | reroute --all."}}), &["revision"])},
        {"name":"import", "effectCategories":["read","mutate"], "description":"Import assets.",
            "inputSchema":{"type":"object","oneOf":[
                object(json!({"revision":revision,"footprint":footprint,"preview":{"type":"boolean"}}), &["revision","footprint"]),
                object(json!({"revision":revision,"format":{"enum":["netlist","dxf","svg","kicad_netlist"]},"path":text,"preview":{"type":"boolean"}}), &["revision","format","path"]),
                object(json!({"revision":revision,"format":{"const":"kicad_pcb"},"path":text,"preview":boolean,"evidence":boolean,
                    "options":object(json!({"identity_source":text,"net_aliases":{"type":"object","additionalProperties":name},"reject_loss":reject_loss,"maximum_rounding_error_um":{"type":"number","minimum":0,"maximum":0.5},"model_roots":{"type":"array","maxItems":16,
                        "items":object(json!({"alias":name,"path":{"type":"string","minLength":1}}),&["alias","path"])}}),&[])}),
                    &["revision","format","path"]),
                object(json!({"revision":revision,"format":{"const":"kicad"},"path":text,"preview":{"type":"boolean"},"evidence":boolean,
                    "options":object(json!({"reject_loss":reject_loss,"maximum_rounding_error_um":{"type":"number","minimum":0,"maximum":0.5},"id":name,"library_revision":library_rev,"source":text,
                        "pin_map":{"type":"object","additionalProperties":{"anyOf":[name,{"type":"null"}]}},
                        "assembly":{"enum":["smd","through_hole","bare_land","wire_termination"]},
                        "body":object(json!({"min":point,"max":point,"height":dimension}), &["min","max","height"]),
                        "courtyard":rectangle
                    }), &[])
                }), &["revision","format","path"])
            ]}},
        {"name":"inspect", "effectCategories":["read"], "description":"Reports and help.",
            "inputSchema":selected},
        {"name":"viewer", "effectCategories":["read"], "description":"Local loopback board viewer.",
            "inputSchema":object(json!({"action":{"enum":["start","stop"]},
                "port":{"type":"integer","minimum":0,"maximum":65535},"revision":revision}), &["action"])},
        {"name":"tx", "effectCategories":["read","mutate","publish"], "description":"Inspect or audit project history, manage checkpoints, or undo.",
            "inputSchema":tx_input},
        {"name":"project/open","effectCategories":["read"],"description":"Open a revision of the bound project.",
            "inputSchema":object(json!({"project":{"type":"string"},"revision":revision,"checkpoint":name}),&["project","revision"])},
        {"name":"export", "effectCategories":["publish"], "description":"Export artifacts and return paths.",
            "inputSchema":export_input},
        {"name":"library", "effectCategories":["read","mutate","publish"], "description":"Manage parts and local packs. See inspect topic library.",
            "inputSchema":{"type":"object","oneOf":[
                object(json!({"action":{"const":"publish"},"catalog":catalog,"revision":revision,
                    "component":name,"key":key,"metadata":metadata,"model":text,"preview":boolean}),
                    &["action","catalog","revision","component","key"]),
                object(json!({"action":{"const":"export_project_pack"},"revision":revision,"catalog":catalog,
                    "path":text,"preview":boolean}), &["action","path"]),
                object(json!({"action":{"const":"write_reduced_catalog"},"catalog":catalog,"path":text}),
                    &["action","catalog","path"]),
                object(json!({"action":{"const":"unpublish"},"catalog":catalog,"key":key}),
                    &["action","catalog","key"]),
                object(json!({"action":{"const":"unused_revisions"},"revision":revision}), &["action"]),
                object(json!({"action":{"const":"audit_dependencies"},"revision":revision,"catalog":catalog}),
                    &["action","catalog"]),
                object(json!({"action":{"const":"dependency_manifest"},"revision":revision,"path":text}),
                    &["action"]),
                object(json!({"action":{"const":"consumers"},"revision":revision,"key":key}),
                    &["action","key"]),
                object(json!({"action":{"const":"preview_upgrade"},"revision":revision,"reference":name,"target":key,"catalog":catalog,
                    "pin_map":{"type":"array","items":object(json!({"from":name,"to":{"anyOf":[name,{"type":"null"}]}}), &["from","to"]) }}),
                    &["action","reference","target"]),
                object(json!({"action":{"const":"review_upgrade_batch"},"revision":revision,"upgrades":{"type":"array",
                    "minItems":1,"maxItems":512,"items":object(json!({"reference":name,"from":key,"target":key,
                        "catalog":catalog,"pin_map":{"type":"array","items":object(json!({"from":name,"to":{"anyOf":[name,{"type":"null"}]}}), &["from","to"])}}),
                        &["reference","from","target"])},"evidence":boolean}), &["action","upgrades"]),
                object(json!({"action":{"const":"preview_pack_sync"},"before":text,"after":text,
                    "before_revision":{"type":"integer","minimum":1,"maximum":u32::MAX},
                    "after_revision":{"type":"integer","minimum":1,"maximum":u32::MAX},"project_revision":revision,"evidence":boolean}),
                    &["action","before","after","before_revision","after_revision"]),
                object(json!({"action":{"const":"evaluate_fork"},"catalog":catalog,"key":key,"evidence":boolean}),
                    &["action","catalog","key"]),
                object(json!({"action":{"const":"compare"},"catalog":catalog,"from":key,"to":key}),
                    &["action","catalog","from","to"]),
                object(json!({"action":{"const":"import_pack"},"catalog":catalog,"path":text,"preview":boolean,
                    "review_evidence":boolean,"keep_local":object(json!({"key":key,"local_sha256":text,"incoming_sha256":text}), &["key","local_sha256","incoming_sha256"])}),
                    &["action","catalog","path"]),
                object(json!({"action":{"const":"export_pack"},"catalog":catalog,"path":text,
                    "parts":{"type":"array","minItems":1,"maxItems":4096,"items":key},"preview":boolean}),
                    &["action","catalog","path","parts"])
            ]}}
    ]})
}

fn tools(full_schema: bool, has_catalogs: bool) -> Value {
    let mut discovery = full_tools().clone();
    if !has_catalogs && !full_schema {
        discovery["tools"]
            .as_array_mut()
            .expect("tools array")
            .retain(|tool| tool["name"] != "library");
    }
    if !has_catalogs
        && let Some(library) = discovery["tools"]
            .as_array_mut()
            .expect("tools array")
            .iter_mut()
            .find(|tool| tool["name"] == "library")
    {
        library["inputSchema"]["oneOf"]
            .as_array_mut()
            .expect("library action array")
            .retain(|action| {
                matches!(
                    action["properties"]["action"]["const"].as_str(),
                    Some(
                        "consumers"
                            | "preview_upgrade"
                            | "dependency_manifest"
                            | "export_project_pack"
                            | "unused_revisions"
                            | "unpublish"
                    )
                )
            });
    }
    if !full_schema {
        let tools = discovery["tools"].as_array_mut().expect("tools array");
        for tool in tools {
            match tool["name"].as_str() {
                Some("apply") => {
                    let revision = tool["inputSchema"]["properties"]["revision"].clone();
                    tool["inputSchema"] = object(
                        json!({"revision":revision,"edits":{"type":"array","maxItems":crate::engine::MAX_BATCH_EDITS,"items":{"type":"object"}},
                            "route":{"type":"string"},"dry_run":{"type":"boolean"},"fingerprint":{"type":"string"},"auto_place":{"type":"object"}}),
                        &["revision"],
                    );
                }
                Some("export") => {
                    tool["inputSchema"] = object(
                        json!({"revision":{"type":"integer"},"panel":{"type":"object"},"format":{"enum":["preview","fab","panel","schematic","schematic_hierarchy","schematic_print","electrical_contracts","electrical_contract_evidence","svg","mask","paste","glb","mechanical_glb","stackup_svg","insertion","polarity","stl","obj","3mf","kicad_pcb","kicad_footprints"]},
                            "render":{"type":"object"},"kicad_version":{"enum":["legacy","modern"]},"variant":{"type":"string"},"member_digests":{"type":"boolean"},"issue_ledger":{"type":"boolean"},"verification_report":{"type":"boolean"},"publish_directory":{"type":"string"},"assembly_archive":{"type":"string"},"workflow_directory":{"type":"string"},"release":{"type":"boolean"},"sheet":{"type":"string"},"uncoupled_pair":{"type":"string"}}),
                        &[],
                    );
                }
                Some("inspect") => {
                    tool["description"] =
                        json!("Inspect boards. Use topic tool:inspect for options.");
                    tool["inputSchema"] = json!({"type":"object","properties":{
                        "revision":{"type":"integer"},"view":{"type":"string"},
                        "topic":{"type":"string"},"page":{"type":"object"},
                        "inline_bytes":{"type":"integer","minimum":256,"maximum":1048576},
                        "relative_reports":{"type":"boolean","description":"Return a project-directory-relative reference for a local report."},
                        "net":{"type":"string"},
                        "requests":{"type":"array","minItems":1,"maxItems":crate::engine::MAX_BATCH_INSPECTIONS,"items":{"type":"object","properties":{"view":{"enum":["stackup","net_membership"]},"net":{"type":"string"},"key":{"type":"string"}},"required":["view"]}},
                        "panel":{"type":"object","properties":{
                            "keepaway_regions":{"type":"array","items":{"type":"object","properties":{
                                "name":{"type":"string"},"role":{"enum":["outline","copper","assembly","tooling"]},
                                "min_mm":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2},
                                "max_mm":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2}
                            },"required":["name","min_mm","max_mm"],"additionalProperties":false}
                        }}},
                        "signoff_checks":{"type":"array","items":{"type":"object","properties":{
                            "name":{"type":"string"},"status":{"enum":["pending","accepted","superseded"]},
                            "evidence_path":{"type":"string"}},"required":["name","status","evidence_path"],"additionalProperties":false}}
                    }});
                }
                Some("import") => {
                    let schema = &mut tool["inputSchema"];
                    *schema = object(
                        json!({"revision":schema["oneOf"][0]["properties"]["revision"],
                            "preview":{"type":"boolean"}, "footprint":{"type":"object"},
                            "format":{"enum":["kicad","netlist","dxf","svg","kicad_pcb","kicad_netlist"]},
                            "path":{"type":"string"},"options":{"type":"object"}}),
                        &["revision"],
                    );
                }
                Some("tx") => {
                    tool["description"] = json!("History and recovery. See inspect topic tx.");
                    tool["inputSchema"]["properties"]["action"] = json!({"type":"string"});
                }
                Some("library") => {
                    let actions = if has_catalogs {
                        json!([
                            "publish",
                            "compare",
                            "consumers",
                            "import_pack",
                            "export_pack"
                        ])
                    } else {
                        json!(["consumers", "preview_upgrade"])
                    };
                    tool["inputSchema"] = object(
                        json!({"action":{"enum":actions},
                            "catalog":{"type":"integer"},"revision":{"type":"integer"},
                            "component":{"type":"string"},"key":{"type":"object"},
                            "metadata":{"type":"object"},"model":{"type":"string"},
                            "from":{"type":"object"},"to":{"type":"object"},
                            "reference":{"type":"string"},"target":{"type":"object"},"pin_map":{"type":"array"},
                            "path":{"type":"string"},"parts":{"type":"array","items":{"type":"object"}},
                            "preview":{"type":"boolean"}}),
                        &["action"],
                    );
                }
                _ => {}
            }
        }
    }
    discovery
}

/// Return the compact local tool catalog and optionally restrict it to one effect.
pub fn local_tool_catalog(effect: Option<&str>, has_catalogs: bool) -> Result<Value> {
    let mut catalog = tools(false, has_catalogs);
    if let Some(effect) = effect {
        if !matches!(effect, "read" | "mutate" | "publish") {
            return Err(crate::error::CallError::new(
                crate::error::tool_codes::INVALID_ARGUMENTS,
                format!("Unknown tool effect {effect:?}."),
            )
            .at("effect")
            .into());
        }
        catalog["tools"]
            .as_array_mut()
            .expect("compact tool catalog")
            .retain(|tool| tool["effectCategories"] == json!([effect]));
    }
    Ok(catalog)
}

fn export_feature_gates() -> Value {
    json!({
        "step":{"request":{"format":"step","experimental":true}},
        "blend":{"request":{"format":"blend","experimental":true}},
        "modern_kicad_board":{
            "request":{"format":"kicad_pcb","kicad_version":"modern"},
            "board_format_version":crate::kicad_export::MODERN_BOARD_VERSION
        }
    })
}

pub(crate) fn capabilities(engine: &Engine) -> Value {
    let [minimum, maximum] = crate::project::supported_format_range();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path = |name: &str| {
        let executable = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        std::env::split_paths(&path).any(|dir| {
            let Ok(metadata) = dir.join(&executable).metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                metadata.is_file()
            }
        })
    };
    let discovery = tools(true, engine.has_catalogs());
    let schema = |name: &str| {
        &discovery["tools"]
            .as_array()
            .expect("tool registry")
            .iter()
            .find(|tool| tool["name"] == name)
            .expect("tool name")["inputSchema"]
    };
    let current = engine.project_feature_format().ok();
    let minimum_symptom_format = crate::project::SERVICE_SYMPTOM_TREE_FORMAT;
    json!({"topic":"capabilities","help":{
        "project_format":{"minimum":minimum,"maximum":maximum,"current_feature_format":current},
        "native_action_support":[{
            "tool":"tx","action":"service_symptom_tree",
            "minimum_format":minimum_symptom_format,
            "available":current.map(|format| format >= minimum_symptom_format),
        }],
        "feature_gates":{"export":export_feature_gates()},
        "tool_response_version":TOOL_RESPONSE_VERSION,
        "protocol":PROTOCOL,
        "catalogs":{"configured":engine.has_catalogs()},
        "external_tools":{"blender":{"on_path":on_path("blender")},"kicad_cli":{"on_path":on_path("kicad-cli")}},
        "formats":{"export":schema("export")["properties"]["format"]["enum"],
                   "import": schema("import")["oneOf"]},
    }})
}

fn example(name: &str) -> Option<Value> {
    Some(match name {
        "apply" => json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,15]}]}),
        "find" => json!({"query":"R-0805"}),
        "import" => json!({"revision":1,"preview":true,"footprint":{
            "op":"footprint","id":"DEMO-PAD","revision":1,"description":"Single demo land","source":"Etchline example",
            "pads":{"1":{"at":[0,0],"diameter":0.8}}
        }}),
        "inspect" => json!({"view":"board"}),
        "export" => json!({"format":"svg","side":"top"}),
        "tx" => json!({"action":"status"}),
        "library" => json!({"action":"unused_revisions"}),
        "project/open" => json!({"project":"board.etch","revision":0}),
        "viewer" => json!({"action":"stop"}),
        _ => return None,
    })
}

pub(crate) fn help(topic: &str) -> Result<Value> {
    let discovery = full_tools();
    let schema = |name| {
        &discovery["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .find(|tool| tool["name"] == name)
            .expect("known tool")["inputSchema"]
    };
    let operations = schema("apply")["properties"]["edits"]["items"]["oneOf"]
        .as_array()
        .expect("edit variants");
    let imports = schema("import")["oneOf"]
        .as_array()
        .expect("import variants");
    if let Some(name) = topic.strip_prefix("tool:") {
        let arguments = example(name).ok_or("unknown tool help topic")?;
        return Ok(
            json!({"topic":topic,"help":{"schema":schema(name),"example":{"tool":name,"arguments":arguments}}}),
        );
    }
    let details = match topic {
        "operations" => {
            let mut operations = discovery["tools"].clone();
            for operation in operations.as_array_mut().expect("tools array") {
                let name = operation["name"].as_str().expect("operation name");
                let export = name == "export";
                operation["responseSchemas"] = responses::shapes(name);
                if export {
                    operation["featureGates"] = export_feature_gates();
                }
                operation["aliases"] = if export {
                    json!({"format":{"kicad":"kicad_pcb"}})
                } else {
                    json!({})
                };
            }
            json!({
                "tool_response_version":TOOL_RESPONSE_VERSION,
                "operations":operations,
                "compatibility":{
                    "unknown_optional_properties":"ignore",
                    "existing_required_properties":"retain",
                    "existing_property_types":"retain",
                    "breaking_changes":"increment_tool_response_version"
                }
            })
        }
        "operation_history" => json!({
            "inspect":{"view":"operations"},
            "lookup":{"view":"operations","operation_id":"OPERATION_ID"},
            "scope":"Recent outcomes for apply, import and export in the current MCP session.",
            "cancellation":"A notifications/cancelled notification can cancel a queued request by JSON-RPC request ID before dispatch. Requests already executing finish normally."
        }),
        "capability_diff" => json!({
            "inspect":{"view":"capability_diff","before":{},"after":{}},
            "details":"Compare saved capability objects. Paths are sorted JSON pointers. Arrays are compared as whole values, preserving their order."
        }),
        "errors" => json!({
            "tool_response_version":TOOL_RESPONSE_VERSION,
            "codes":crate::error::tool_codes::ALL,
            "recovery":crate::error::tool_codes::ALL.iter().copied()
                .filter_map(|code| crate::error::tool_codes::recovery(code).map(|action| (code, action)))
                .collect::<std::collections::BTreeMap<_, _>>(),
        }),
        "tx" => json!({"schema":schema("tx")}),
        "quickstart" => json!({
            "start":"A missing project is revision 0. Use tx status for an existing project.",
            "example":{"tool":"apply","arguments":{"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[38,27]}]}},
            "next":"Add parts and connect nets with apply, then route, inspect and export.",
            "topics":["capabilities","operations","operation_history","capability_diff","errors","tool:<name>","edits","edit:<op>","import","import:<format>","route","keepout","silkscreen","net_classes","differential_pairs","copper_pour","ratsnest","placement","compare","locked_copper","assembly","stackup","dfm","schematics","rendering","viewer","library"]
        }),
        "edits" => json!({
            "dry_run":"Set dry_run to true for inline ERC, DRC, placement and ratsnest deltas without saving files.",
            "units":"PCB coordinates use mm and clockwise rotations; schematic coordinates use SVG units.",
            "operations":operations.iter().map(edit_name).collect::<Vec<_>>(),
            "lookup":{"topic":"edit:place"}
        }),
        "route" => json!({
            "neighbors":{"view":"route_neighbors","track_point":{"track":"trace-id","at":[5,8]}},
            "pick":{"view":"route_pick","track_point":{"track":"trace-id","at":[5.1,8.2]}},
            "chain":{"view":"route_chain","track_point":{"track":"trace-id","at":[5,8]}},"schema":schema("apply")["properties"]["route"],
            "example":{"revision":1,"route":"route"},
            "paired":{"revision":3,"route":"route pair USB"},
            "coupled":{"revision":3,"route":"route pair USB --coupled"},
            "reroute":{"revision":4,"route":"reroute SDA SCL"},
            "full_board":{"revision":4,"route":"reroute --all"},
            "options":"Append --search-nodes N (1–12000), --no-retry, or --allow-manual. Manual and legacy copper is retained by default. The retry budget is shared across a maximum of six trials. Waypoint routes skip rip-up. Autorouted vias are through holes by default; use the set_via_spans edit to allow exact partial transitions for a net, after which only those spans (or none, reverting to through-only) are permitted.",
            "diagnostics":"Open the route report for endpoint groups and nearby object IDs for each remaining connection. Nearby copper is a candidate obstruction. The reason identifies a proven barrier or the stage that stopped the search."}),
        "rendering" => json!({
            "schema":schema("export")["properties"]["render"],
            "example":{"format":"glb","revision":2,"render":{"preset":"high","view":"isometric","solder_mask":"matte_black","surface_finish":"enig","transparent":true,"width":3840,"height":2160}},
            "details":"Render writes GLB and a scene settings report. Blender is optional for stills and render-ready scenes."
        }),
        "viewer" => json!({
            "schema":schema("viewer"),
            "start":{"action":"start","port":0},
            "stop":{"action":"stop"},
            "details":"The server binds only to 127.0.0.1. It serves the session's pinned revision locally and accepts only bounded same-host GET requests."
        }),
        "schematics" => json!({
            "examples":[
                {"op":"add_schematic_sheet","id":"power","name":"Power"},
                {"op":"set_schematic_sheet_parent","id":"power","parent":"root"},
                {"op":"assign_symbol_sheet","id":"U1","sheet":"power"},
                {"op":"assign_symbol_sheet","id":"U1","sheet":"root"},
                {"op":"schematic_port","sheet":"root","name":"SUPPLY","net":"VBUS","direction":"output"},
                {"op":"schematic_port","sheet":"power","name":"SUPPLY","net":"VBUS","direction":"input"},
                {"op":"schematic_power_flag","net":"VBUS","enabled":true}
            ],
            "details":"Sheet IDs, parent relationships, symbol ownership, typed ports, named voltage domains, directional level-shifter boundaries, explicit port bindings, and power flags are revisioned. Named sheets form a checked tree under root. Parent and child ports must share a name and have compatible directions; different declared voltage domains report the exact parent and child port path. Declare a level shifter with explicit input/output pins and source/target domains; ERC checks the actual pin-net domains and reports a reversed declaration. Local net labels stay local; bind_schematic_port joins adjacent parent/child port nets into deterministic electrical net_groups, and unbind_schematic_port separates them. Unbound different net labels retain the sheet_port_net_mismatch ERC warning. A power flag asserts an external power source for ERC. Select a saved sheet with inspect view schematic or erc plus sheet, or export format schematic plus sheet."
        }),
        "assembly" => json!({
            "variant":{"op":"assembly_variant","name":"partial","populate":{"C2":false}},
            "library_metadata":{"op":"footprint","id":"USB-C","revision":2,
                "description":"USB connector","source":"catalog","pads":{},
                "metadata":{"manufacturer":"Example","manufacturer_part_number":"ABC-123",
                    "supplier_sku":"STOCK-42","package_height_mm":3.2}},
            "component_override":{"op":"assembly_metadata","id":"J1",
                "metadata":{"manufacturer_part_number":"ABC-123","package_height_mm":3.2},
                "clear":["manufacturer"]},
            "pad":{"op":"pad_apertures","pad":"U1.1","settings":{"mask_expansion":0.05,"paste_expansion":-0.025}},
            "net_via_tenting":{"op":"net_via_tenting","net":"GND","tenting":{"top":false,"bottom":true}},
            "via_tenting":{"op":"via_tenting","id":"stitch-1","tenting":{"top":true}},
            "stitch_vias":{"op":"stitch_vias","id_prefix":"GND-STITCH","net":"GND",
                "pitch_mm":5,"clearance_mm":0.25,"edge_setback_mm":1,"avoid_keepouts":true},
            "inspect":[{"view":"assembly"},{"view":"pads"}],
            "fabrication":{"format":"fab","variant":"partial","stencil":true},
            "preview":[{"format":"paste","side":"bottom","variant":"partial"},{"format":"mask","side":"top"}],
            "details":"Populate defaults to true. Pad edits replace the override, with unspecified settings inherited from the footprint. Assembly metadata on a footprint revision can be overridden per component; clear lists fields that must not inherit their footprint or library value. Effective values and cleared fields appear in inspect assembly; populated values appear in BOM/CPL. Package height is in mm. Expansions are signed distances per edge in mm. paste_margin_ratio adds a percentage of each pad dimension to per-edge paste clearance, then combines it with absolute paste_expansion. Set paste_enabled to false to deliberately omit an eligible aperture. Exposed vias are checked for a 0.10 mm mask web and 0.25 mm board-edge clearance."
        }),
        "library" => json!({
            "configure":"Prepend --catalog PATH.json before the CLI subcommand or mcp. Repeat for additional catalogs. Indices start at zero in configured order. Use an existing parent directory.",
            "cli":"Run etchline --catalog PATH.json library PROJECT REQUEST.json with a request below. Run find PROJECT --batch REQUEST.json for the find example.",
            "schema":schema("library"),
            "find":{"queries":["UART-TEST-3"],"exact":true,"limit":1,"package":"UART-TEST-3",
                "electrical":{"signals":"uart"},"verification":"source_checked","pins":true,"source":true,"assets":true},
            "compare":{"action":"compare","catalog":0,
                "from":{"namespace":"etchline-ref","part":"UART-TEST-3","revision":1},
                "to":{"namespace":"etchline-ref","part":"UART-TEST-3","revision":2}},
            "publish":{"action":"publish","catalog":0,"revision":1,"component":"J2",
                "key":{"namespace":"etchline-ref","part":"UART-TEST-3","revision":1},
                "metadata":{"package":"UART-TEST-3","electrical":{"signals":"uart"},"verification":"source_checked",
                    "sources":[{"document":"fixtures/usb-uart.json","revision":"b6a268b"}]},"preview":true},
            "export":{"action":"export_pack","catalog":0,"path":"uart-library.zip",
                "parts":[{"namespace":"etchline-ref","part":"UART-TEST-3","revision":1}],"preview":true},
            "import":{"action":"import_pack","catalog":0,"path":"uart-library.zip","preview":true},
            "place":{"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[38,27]},
                {"op":"use_part","part":"etchline-ref:UART-TEST-3","library_revision":1,"catalog":0},
                {"op":"place","id":"J2","part":"etchline-ref:UART-TEST-3","library_revision":1,"at":[5,8],"rotation":0,"side":"top"}]},
            "preview":"Omit preview or set it to false to write. Import previews check the whole pack and list up to 20 entries.",
            "models":"Set publish.model to an Etchline mesh JSON file, with units um and triangles of [x,y,height] integer vertices. A pack carries the original mesh bytes and verifies them with SHA-256. Configure a catalog imported from the pack to render the exact model."
        }),
        "ratsnest" => json!({
            "inspect":{"view":"ratsnest","net":"SDA"},
            "overlay":{"format":"svg","ratsnest":true},
            "details":"The report contains pad groups, missing pads and links in micrometers. Counts use placed groups and the same electrically valid connections as DRC."
        }),
        "placement" => json!({
            "inspect":{"view":"placement"},
            "initial_preview":{"view":"auto_place","max_placements":8},
            "preview":{"view":"placement","revision":4,
                "movement":{"id":"U1","at":[16,9],"rotation":90,"side":"bottom"}},
            "apply":{"revision":4,"edits":[{"op":"move_component","id":"U1","at":[16,9],"rotation":90,"side":"bottom"}]},
            "placement_lock":{"op":"set_component_lock","id":"U1","locked":true},
            "courtyard":{"min":[-2,-1],"max":[3,1]},
            "details":"Rotations accept millidegrees. Courtyard previews check edges, cutouts, keepouts, connectivity and locked copper. arc_track and inner_arc_track add circular traces. Gerber preserves representable arcs; KiCad supports copper arcs. auto_place previews deterministic candidates or applies them atomically. trial_route compares disposable routes."
        }),
        "compare" => json!({
            "inspect":{"view":"compare","against":3,"revision":4,"trial_route":true},
            "copper_diff":{"view":"compare","against":3,"revision":4,"copper_diff":"top"},
            "silk_diff":{"view":"compare","against":3,"revision":4,"silk_diff":"top"},
            "schematic_diff":{"view":"compare","against":3,"revision":4,"schematic_diff":true},
            "estimate":"Minimum spanning tree of pad centers using max(dx,dy) + floor(414 * min(dx,dy) / 1000) in micrometers. The remaining estimate contracts each connected group before building the tree.",
            "trial":"Trials reroute disposable copies under the same search limits. Set search_nodes with trial_route to override nodes per search on both sides. CLI accepts the same inspect object through --request."
        }),
        "locked_copper" => json!({
            "inspect":{"view":"copper","net":"3V3"},
            "lock":{"revision":4,"edits":[{"op":"lock_copper","objects":["track/power","via/power"]}]},
            "clear":{"revision":5,"edits":[{"op":"clear_route","net":"3V3"}]},
            "reroute":{"revision":5,"route":"reroute SDA SCL"},
            "unlock":{"revision":5,"edits":[{"op":"unlock_copper","objects":["track/power"]},{"op":"delete_copper","id":"track/power"}]},
            "details":"Use track/ID and via/ID from the copper report. Clears and selected reroutes report retained objects. To replace copper, unlock, delete, and add it in the same edit batch."
        }),
        "differential_pairs" => json!({
            "units":"Edit dimensions are millimeters with micrometer precision; spacing is edge to edge. The rules report uses micrometers.",
            "define":{"revision":1,"edits":[
                {"op":"differential_pair","id":"USB","nets":["USB_DP","USB_DM"],
                    "spacing_mm":0.2,"width_mm":0.2,"max_length_mm":100,"max_skew_mm":0.05}]},
            "delete":{"revision":2,"edits":[
                {"op":"delete_differential_pair","id":"USB"}]},
            "review":{"view":"rules"},
            "details":"List positive and negative nets in that order. Both nets must exist, and each net may belong to one pair. Delete a pair before replacing it or removing either net. These fields record the routing targets and limits for inspection.",
            "topics":["edit:differential_pair","edit:delete_differential_pair"]
        }),
        "net_classes" => json!({
            "units":"Edit dimensions are in mm. The rules report is in micrometers. requested_impedance_ohm is a separate design target and is not a measurement.",
            "review":{"view":"rules"},
            "example":{"revision":2,"edits":[
                {"op":"net_class","name":"power","revision":1,"trace_width":0.5,
                    "clearance":0.25,"via_land":0.85,"via_drill":0.45,
                    "trace_profile":{"revision":1,"layer":"top","trace_width_mm":0.65}},
                {"op":"assign_net_class","net":"3V3","class":"power"}]},
            "revision":"Define a higher class revision to update assigned nets. A trace_profile is a requested layer-specific width for newly routed copper; existing traces and unassigned nets keep their current widths. expected_return_net records which named reference net plane review should compare. Inspect rules for affected existing copper. Assign default to reset a net.",
            "route":{"revision":3,"edits":[{"op":"clear_route","net":"3V3"}],"route":"route 3V3"}
        }),
        "copper_pour" => json!({
            "review":{"view":"pour"},
            "example":{"revision":3,"edits":[{"op":"copper_pour","net":"GND","layer":"bottom",
                "min":[0,0],"max":[38,27],"connection":"thermal","thermal_gap":0.25,"spoke_width":0.25}]},
            "polygon_example":{"revision":3,"edits":[{"op":"copper_pour","id":"ground-plane","net":"GND","layer":"bottom",
                "polygon":[[1,1],[14,1],[14,6],[7,6],[7,14],[1,14]],"connection":"solid"}]},
            "cutout_example":{"revision":3,"edits":[{"op":"copper_pour","id":"ground-plane","net":"GND","layer":"bottom",
                "polygon":[[1,1],[14,1],[14,14],[1,14]],"cutouts":[[[5,5],[9,5],[9,9],[5,9]]],"connection":"solid"}]},
            "edit":"Set bounds or a named polygon to replace a pour. Named polygon pours may include strictly contained, non-touching cutout contours. Layer accepts top, bottom, or a configured inner-layer name. Higher integer priority wins same-layer overlap; equal priorities resolve by ascending id. Optional clearance in mm raises, never lowers, the board/net-rule floor. Thermal spokes default to axis_aligned; diagonal adds 45-degree spokes and both adds both sets. KiCad export reports pour cutouts as unsupported. Use delete_copper_pour with id for named pours.",
            "routing":"Routing works on explicit copper first. The pour is recalculated from the resulting revision. Review final connectivity using inspect.",
            "units":"Native top-view mm. The fill report contains contours in micrometers."
        }),
        "silkscreen" => json!({
            "units":"Native top-view mm. Text anchors use the top of the capital strokes. Bottom text is mirrored before clockwise rotation.",
            "review":{"view":"silkscreen"},
            "preview":{"format":"svg","side":"bottom"},
            "edit":"Set or replace silk_text by ID. Use silk_line with replace:true to replace a stroke. Use delete_silk to remove either.",
            "topics":["edit:silk_text","edit:silk_line","edit:delete_silk","edit:generate_silk_refs"],
            "references":{"op":"generate_silk_refs"},
            "example":{"revision":2,"edits":[
                {"op":"silk_text","id":"usb","text":"USB","at":[33,11],"side":"top","rotation":0,
                    "height":1.05,"width":0.15,"align":"center"},
                {"op":"silk_line","id":"pin-1-mark","side":"top","from":[31,12],"to":[31,12],"width":0.35}
            ]}
        }),
        "pad_geometry" => json!({
            "details":"Use shape.size and optional corner_radius for rectangular copper, shape.polygon for a validated polygonal land in footprint-local millimeters, or trapezoid_delta for an imported trapezoid. Polygon and trapezoid mask and paste apertures cannot be expanded. Use a numeric drill for a circular bore and drill_offset for its local center, or slot for a plated slot. Positions are in footprint-local millimeters and rotation is clockwise in the native top view.",
            "inspect":{"view":"pads"},
            "example":{"op":"footprint","id":"SLOT","revision":1,"description":"Slotted terminal","source":"Example",
                "pads":{"1":{"at":[0,0],"shape":{"size":[3,1.5],"corner_radius":0.2},"drill":0.8,"drill_offset":[0.2,-0.1],
                    "slot":{"center":[0.1,0],"width":0.8,"length":2.2,"rotation":0}},
                    "2":{"at":[4,0],"shape":{"size":[2,1],"trapezoid_delta":[0.4,0]}},
                    "3":{"at":[7,0],"shape":{"polygon":[[0,0],[2,0],[2,1],[1,1],[1,2],[0,2]]}}}}
        }),
        "stackup" => json!({
            "inspect":{"view":"stackup"},
            "apply":{"revision":1,"edits":[{"op":"set_board_thickness","thickness_mm":2.4},{"op":"set_copper_layers","inner":["plane-gnd","plane-power"]}]},
            "details":"Thickness defaults to 1.6 mm (0.1–10 mm, 1 µm precision). Copper order is top, named inner layers, then bottom. Inner tracks require configured layers. Vias default through; explicit spans restrict connectivity and split fabrication drill files. Engineering GLB estimates blind and buried depths. KiCad maps ordered layers and supported spans; microvias remain unsupported."
        }),
        "dfm" => json!({
            "compare":{"view":"dfm_compare"},
            "inspect":{"view":"dfm"},
            "select":{"op":"dfm_preset","preset":"jlcpcb_standard"},
            "override":{"op":"dfm_rules","rules":{"minimum_trace_width_mm":0.2,"minimum_copper_edge_clearance_mm":0.3,"minimum_mask_web_mm":0.1,"minimum_copper_web_mm":0.2,"minimum_paste_web_mm":0.15,"stencil_thickness_mm":0.15,"minimum_paste_area_ratio":0.66,"trace_current_copper_thickness_mm":0.035,"trace_current_temperature_rise_c":10,"microstrip_reference_plane_distance_mm":0.18,"microstrip_relative_permittivity":4.2,"stripline_plane_separation_mm":0.8,"stripline_relative_permittivity":4.2,"maximum_drill_aspect_ratio":8.0}},
            "presets":["etchline","jlcpcb_standard","pcbway_standard","oshpark_two_layer"],
            "details":"DFM presets list informational minimum dimensions for selected common processes. Use dfm_rules to override supported minimums in millimeters; omitted values inherit from the selected preset. An empty rules object clears all overrides. maximum_drill_aspect_ratio uses the board thickness for through holes and the configured physical stackup for restricted vias. minimum_paste_web_mm compares enabled paste apertures on each side; the report includes the default population and each named assembly variant. Set stencil_thickness_mm and minimum_paste_area_ratio together for paste area-ratio checks. Set trace_current_temperature_rise_c for IPC-2221A estimates using physical layer copper or an explicit trace_current_copper_thickness_mm override. Set microstrip_reference_plane_distance_mm and microstrip_relative_permittivity together for outer-trace impedance estimates. Set stripline_plane_separation_mm and stripline_relative_permittivity together for inner-trace estimates. Reports state assumptions and limitations; estimates are not ratings and the presets do not certify a design."
        }),
        "keepout" => json!({
            "units":"Edit coordinates use millimeters with micrometer precision. Saved board coordinates are native micrometers.",
            "rectangle":{"revision":1,"edits":[{"op":"keepout","id":"wall","min":[4,4],"max":[6,6]}]},
            "polygon":{"revision":1,"edits":[{"op":"keepout","id":"notch","polygon":[[4,2],[8,2],[8,4],[6,4],[6,8],[4,8]]}]},
            "scoped":{"revision":2,"edits":[{"op":"keepout","id":"tracks-only","min":[4,4],"max":[6,6],"restrictions":{"tracks":true,"vias":false,"pads":false}}]},
            "layers":{"revision":2,"edits":[{"op":"keepout","id":"plane-only","min":[4,4],"max":[6,6],"layers":["plane"],"restrictions":{"components":false}}]},
            "edit":"Set id with either min and max for a rectangle or polygon for a simple contour. Repeat the first point or omit it to close. Polygons reject zero-length, overlapping, and self-intersecting edges and coordinates outside the native range. restrictions defaults every class to true. Set tracks, vias, pads, pours, or components false to exempt that class. Use replace:true to replace the shape, layer selection and restrictions of an existing keepout.",
            "geometry":"Track, via, and pad restrictions apply in DRC and routing with the 0.15 mm copper clearance. Via stitching respects via restrictions. Pour fill and full-courtyard placement checks honor their matching restrictions. Concave openings remain usable; the bounding box is not substituted. PNG and SVG previews hatch keepouts.",
            "example":{"revision":2,"edits":[{"op":"keepout","id":"notch","polygon":[[4,2],[8,2],[8,4],[6,4],[6,8],[4,8]]}]}
        }),
        "board_profile" => json!({
            "details":"Contours use millimeters at micrometer precision. Cutouts must be inside and disjoint. outer_segments and cutout_segments accept ordered lines and arcs with exact start/mid/end data. Geometry uses deterministic tessellation (10 µm target, at most 512 chords). SVG, Gerber and KiCad Edge.Cuts preserve supported arcs; experimental STEP reports unsupported curves.",
            "inspect":{"view":"profile"},
            "example":{"revision":0,"edits":[{"op":"board_profile","outer":[[0,0],[20,0],[20,10],[10,10],[10,20],[0,20],[0,0]],"cutouts":[[[2,2],[5,2],[5,5],[2,5],[2,2]]]}]},
            "arc_example":{"revision":0,"edits":[{"op":"board_profile","outer_segments":[
                {"type":"line","start":[0,0],"end":[15,0]},
                {"type":"arc","start":[15,0],"mid":[19,2],"end":[20,5]},
                {"type":"line","start":[20,5],"end":[20,10]},
                {"type":"line","start":[20,10],"end":[0,10]},
                {"type":"line","start":[0,10],"end":[0,0]}
            ]}]}
        }),
        "kicad" => json!({
            "import":[{"revision":0,"format":"kicad_pcb","path":"board.kicad_pcb","preview":true},{"revision":1,"format":"kicad_netlist","path":"board.net","preview":true}],
            "export":[{"format":"kicad_pcb"},{"format":"kicad_footprints"}],
            "details":"See docs/asset-imports.md for supported geometry and migration diagnostics."
        }),
        "import" => {
            json!({"formats":["native","kicad","netlist","dxf","svg","kicad_pcb","kicad_netlist"],
            "lookup":{"topic":"import:kicad"},
            "example":{"revision":0,"format":"svg","path":"outline.svg","preview":true}})
        }
        _ => {
            let selected = if let Some(op) = topic.strip_prefix("edit:") {
                edit_schema(op).cloned()
            } else if let Some(format) = topic.strip_prefix("import:") {
                imports
                    .iter()
                    .find(|schema| {
                        let kind = &schema["properties"]["format"];
                        kind["const"] == format
                            || kind["enum"]
                                .as_array()
                                .is_some_and(|values| values.iter().any(|v| v == format))
                            || (format == "native"
                                && schema["properties"].get("footprint").is_some())
                    })
                    .cloned()
            } else {
                None
            };
            let schema = selected.ok_or("unknown help topic; use quickstart")?;
            if topic == "edit:via" {
                let required = &schema["properties"]["span"]["required"];
                json!({"schema":schema,"conditional_requirements":[{
                    "when_present":"span",
                    "required":required,
                    "description":"Supply the starting and ending copper layers for a via span.",
                }]})
            } else {
                json!({"schema":schema})
            }
        }
    };
    Ok(json!({"topic":topic,"help":details}))
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn new_operation_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static PREFIX: OnceLock<String> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let prefix = PREFIX.get_or_init(|| {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        format!("{:x}-{:x}", std::process::id(), time.as_nanos())
    });
    format!("{prefix}-{:x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn valid_request_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

fn dispatch(
    engine: &Engine,
    discovery: &Value,
    request: Value,
    history: Option<&Operations>,
    operation: Option<Ticket>,
) -> Option<Value> {
    let id = &request["id"];
    let method = request["method"].as_str();
    if request["jsonrpc"] != "2.0"
        || method.is_none()
        || request.get("id").is_some_and(|id| !valid_request_id(id))
    {
        return Some(error(&Value::Null, -32600, "Invalid Request"));
    }
    request.get("id")?;
    let params = &request["params"];
    let result = match method.expect("validated method") {
        "initialize" => {
            let Some(requested) = params["protocolVersion"].as_str() else {
                return Some(error(id, -32602, "Expected protocolVersion"));
            };
            let version = match requested {
                "2025-03-26" | "2025-06-18" | PROTOCOL => requested,
                _ => PROTOCOL,
            };
            let mut reply = json!({"protocolVersion":version,"capabilities":{"tools":{}},
                "serverInfo":{"name":"etchline","version":env!("CARGO_PKG_VERSION")}});
            if let Some(requested) = params["capabilities"]["experimental"].as_object() {
                let supported = [("etchline.batchInspection", 1)];
                let findings: Vec<_> = requested.iter().filter_map(|(key, request)| {
                    let requested_version = request["version"].as_u64();
                    let alternative = supported.iter().find(|(name,_)| *name == key.as_str()).map(|(_,version)| *version);
                    (alternative.is_none() || alternative != requested_version).then(|| json!({
                        "key":key,"requested_version":requested_version,"supported_version":alternative,
                        "supported_protocol_version":version,
                    }))
                }).collect();
                reply["negotiation_findings"] = json!(findings);
                reply["capabilities"]["experimental"] =
                    json!({"etchline.batchInspection":{"version":1}});
            }
            reply
        }
        "ping" => json!({}),
        "tools/list" => discovery.clone(),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Some(error(id, -32602, "Expected tool name"));
            };
            if !discovery["tools"]
                .as_array()
                .expect("tools array")
                .iter()
                .any(|tool| tool["name"] == name)
            {
                return Some(error(id, -32602, "Unknown tool"));
            }
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let call = if let Some(history) = history
                && name == "inspect"
                && args["view"] == "operations"
            {
                history.inspect(args)
            } else {
                engine.call(name, args)
            };
            let (text, failed, recovery, outcome, code) = match call {
                Ok(result) => (result.to_string(), false, None, "success", None),
                Err(error) => {
                    let diagnostic = error.downcast_ref::<crate::error::CallError>();
                    let code = diagnostic.map(|diagnostic| diagnostic.code());
                    let validation = code
                        .is_some_and(|code| code != crate::error::tool_codes::OUTPUT_FILE)
                        || error
                            .downcast_ref::<serde_json::Error>()
                            .is_some_and(|source| source.is_data());
                    let outcome = if validation {
                        "validation_failure"
                    } else {
                        "failure"
                    };
                    (
                        error.to_string(),
                        true,
                        diagnostic.and_then(|diagnostic| diagnostic.recovery()),
                        outcome,
                        code,
                    )
                }
            };
            let mut result = json!({
                "content":[{"type":"text","text":text}],
                "_meta":{(TOOL_RESPONSE_VERSION_KEY):TOOL_RESPONSE_VERSION}
            });
            if failed {
                result["isError"] = json!(true);
            }
            if let (Some(history), Some(operation)) = (history, operation) {
                result["_meta"][OPERATION_ID_KEY] = json!(operation.id);
                history.finish(operation, outcome, code);
            }
            if let Some(action) = recovery {
                result["_meta"][TOOL_RECOVERY_KEY] = json!(action);
            }
            result
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

pub fn serve(engine: &Engine, input: impl BufRead, output: impl Write) -> Result<()> {
    serve_with_schema(engine, input, output, false)
}

// Consume the entire record on an over-limit request so the next record can be served.
fn bounded_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<Option<bool>> {
    line.clear();
    let mut oversized = false;
    loop {
        let buffer = input.fill_buf()?;
        if buffer.is_empty() {
            return Ok((oversized || !line.is_empty()).then_some(oversized));
        }
        let newline = buffer.iter().position(|byte| *byte == b'\n');
        let end = newline.unwrap_or(buffer.len());
        if !oversized && end <= MAX_REQUEST_BYTES - line.len() {
            line.extend_from_slice(&buffer[..end]);
        } else {
            oversized = true;
        }
        input.consume(end + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(Some(oversized));
        }
    }
}

enum Packet {
    Request(Value, Option<Ticket>),
    Error(Value),
}

fn packet(
    input: &mut impl BufRead,
    line: &mut Vec<u8>,
    operations: &Operations,
) -> std::io::Result<Option<Packet>> {
    Ok(match bounded_line(input, line)? {
        None => None,
        Some(true) => Some(Packet::Error(error(
            &Value::Null,
            -32001,
            "Request exceeds 1048576 bytes",
        ))),
        Some(false) => Some(match serde_json::from_slice(line) {
            Ok(request) => {
                let ticket = operations.accept(&request);
                Packet::Request(request, ticket)
            }
            Err(_) => Packet::Error(error(&Value::Null, -32700, "Parse error")),
        }),
    })
}

fn answer(
    packet: Packet,
    engine: &Engine,
    discovery: &Value,
    operations: &Operations,
    output: &mut impl Write,
) -> Result<()> {
    let response = match packet {
        Packet::Error(error) => Some(error),
        Packet::Request(_, Some(ticket)) if !operations.begin(&ticket) => {
            operations.finish(ticket, "cancelled", None);
            None
        }
        Packet::Request(request, ticket) => {
            dispatch(engine, discovery, request, Some(operations), ticket)
        }
    };
    if let Some(response) = response {
        serde_json::to_writer(&mut *output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

pub fn serve_with_schema(
    engine: &Engine,
    mut input: impl BufRead,
    mut output: impl Write,
    full_schema: bool,
) -> Result<()> {
    let discovery = tools(full_schema, engine.has_catalogs());
    let operations = Operations::default();
    let mut line = Vec::new();
    while let Some(packet) = packet(&mut input, &mut line, &operations)? {
        answer(packet, engine, &discovery, &operations, &mut output)?;
    }
    Ok(())
}

/// Serve a live input stream, allowing MCP notifications to cancel queued calls.
pub fn serve_queued(
    engine: &Engine,
    mut input: impl BufRead + Send + 'static,
    mut output: impl Write,
    full_schema: bool,
) -> Result<()> {
    let discovery = tools(full_schema, engine.has_catalogs());
    let operations = Arc::new(Operations::default());
    let (sender, receiver) = mpsc::sync_channel(8);
    let pending = Arc::clone(&operations);
    let reader = std::thread::Builder::new()
        .name("etchline-mcp-input".to_owned())
        .spawn(move || {
            let mut line = Vec::new();
            loop {
                match packet(&mut input, &mut line, &pending) {
                    Ok(Some(packet)) => {
                        if sender.send(Ok(packet)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                }
            }
        })?;
    for packet in receiver {
        answer(packet?, engine, &discovery, &operations, &mut output)?;
    }
    reader.join().map_err(|_| "MCP input thread stopped")?;
    Ok(())
}

fn portable_paths(value: &mut Value, project: &std::path::Path, artifacts: &std::path::Path) {
    crate::native_path::rewrite(value, |path| {
        if path == project {
            return Some(json!("$PROJECT"));
        }
        let suffix = path.strip_prefix(artifacts).ok()?;
        let suffix = suffix
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        Some(json!(format!("$ARTIFACTS/{suffix}")))
    });
}

/// Replay tool-call records from an MCP transcript against a local project.
pub fn replay(
    engine: &Engine,
    artifacts: &std::path::Path,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<()> {
    let discovery = tools(false, engine.has_catalogs());
    let artifacts = std::path::absolute(artifacts)?;
    let mut line = Vec::new();
    while let Some(oversized) = bounded_line(&mut input, &mut line)? {
        if oversized {
            return Err("Transcript record exceeds the MCP request limit".into());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let request: Value = serde_json::from_slice(&line)?;
        if request["method"] != "tools/call" {
            continue;
        }
        let Some(mut response) = dispatch(engine, &discovery, request, None, None) else {
            continue;
        };
        if let Some(text) = response["result"]["content"][0]["text"].as_str()
            && let Ok(mut payload) = serde_json::from_str::<Value>(text)
        {
            let path = engine
                .project_path()
                .canonicalize()
                .or_else(|_| std::path::absolute(engine.project_path()))?;
            let artifacts = artifacts
                .canonicalize()
                .unwrap_or_else(|_| artifacts.clone());
            portable_paths(&mut payload, &path, &artifacts);
            response["result"]["content"][0]["text"] = json!(payload.to_string());
        }
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
    }
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod registry_tests {
    use super::*;

    #[test]
    #[should_panic(expected = "duplicate edit operation outline")]
    fn registry_rejects_duplicate_edit_names() {
        let outline = edit_schema("outline").unwrap();
        edit_registry(vec![outline.clone(), outline.clone()]);
    }
}
