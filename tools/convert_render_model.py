"""Convert a local GLB, OBJ, or STL to EtchlineMeshV2 using Blender 3.3+."""

import argparse
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Euler, Vector


def read_model(path):
    extent = path.stat().st_size
    if not 0 < extent <= 16 * 1024 * 1024:
        raise ValueError("source file must be between 1 byte and 16 MiB")
    bpy.ops.wm.read_factory_settings(use_empty=True)
    if path.suffix.lower() == ".glb":
        bpy.ops.import_scene.gltf(filepath=str(path))
    elif path.suffix.lower() == ".obj":
        if hasattr(bpy.ops.wm, "obj_import"):
            bpy.ops.wm.obj_import(filepath=str(path))
        else:
            bpy.ops.import_scene.obj(filepath=str(path))
    elif path.suffix.lower() == ".stl":
        if hasattr(bpy.ops.wm, "stl_import"):
            bpy.ops.wm.stl_import(filepath=str(path))
        else:
            bpy.ops.import_mesh.stl(filepath=str(path))
    else:
        raise ValueError("convert GLB, OBJ, or STL geometry")
    return [obj for obj in bpy.context.scene.objects if obj.type == "MESH"]


def material_data(material):
    if material is None:
        return {"name": "Unassigned", "color": [0.15, 0.15, 0.15, 1],
                "metallic": 0, "roughness": 0.65}
    color = material.diffuse_color
    metallic = material.metallic
    roughness = material.roughness
    if material.use_nodes:
        shader = next((node for node in material.node_tree.nodes if node.type == "BSDF_PRINCIPLED"), None)
        if shader is not None:
            color = shader.inputs["Base Color"].default_value
            metallic = shader.inputs["Metallic"].default_value
            roughness = shader.inputs["Roughness"].default_value
    return {"name": material.name[:60], "color": list(color), "metallic": metallic, "roughness": roughness}


def triple(values):
    if len(values) != 3 or not all(math.isfinite(value) for value in values):
        raise ValueError("origin and rotation require three finite numbers")
    return values


def convert(args):
    objects = read_model(args.source)
    units = {"m": 1_000_000, "mm": 1000, "um": 1}[args.units]
    origin = Vector(triple(args.origin_um))
    rotation = Euler(tuple(math.radians(value) for value in triple(args.rotation_deg)), "XYZ").to_matrix()
    materials = []
    slots = {}
    faces = []
    for obj in objects:
        mesh = obj.data
        if len(mesh.polygons) + len(faces) > 20_000:
            raise ValueError("asset exceeds 20,000 faces")
        mesh.calc_loop_triangles()
        if hasattr(mesh, "calc_normals_split"):
            mesh.calc_normals_split()
        mirrored = obj.matrix_world.to_3x3().determinant() < 0
        normals = rotation @ obj.matrix_world.to_3x3().inverted_safe().transposed()
        for face in mesh.loop_triangles:
            if len(faces) >= 20_000:
                raise ValueError("asset exceeds 20,000 triangles")
            order = (0, 2, 1) if mirrored else (0, 1, 2)
            points = [rotation @ (units * (obj.matrix_world @ mesh.vertices[face.vertices[i]].co) - origin)
                      for i in order]
            points = [tuple(round(value) for value in point) for point in points]
            if any(point[2] < 0 for point in points):
                raise ValueError("model extends below the footprint plane. Adjust --origin-um and --rotation-deg")
            if any(abs(value) > 200_000 for point in points for value in point):
                raise ValueError("model coordinates exceed the local micrometer bounds")
            a, b, c = map(Vector, points)
            geometric_normal = (b - a).cross(c - a)
            if not geometric_normal.length:
                raise ValueError("triangle collapses at micrometer precision")
            material = mesh.materials[face.material_index] if face.material_index < len(mesh.materials) else None
            if material not in slots:
                if len(materials) >= 32:
                    raise ValueError("model exceeds 32 materials")
                slots[material] = len(materials)
                materials.append(material_data(material))
            face_data = {"points": points, "material": slots[material]}
            corner_normals = [(normals @ mesh.corner_normals[face.loops[i]].vector).normalized()
                              if hasattr(mesh, "corner_normals")
                              else (normals @ mesh.loops[face.loops[i]].normal).normalized() for i in order]
            if all(normal.dot(geometric_normal) > 0 for normal in corner_normals):
                face_data["normals"] = [[round(value, 6) for value in normal] for normal in corner_normals]
            faces.append(face_data)
    if not faces:
        raise ValueError("source contains no triangles")
    manifest = {"version": 2, "units": "um", "source": args.provenance, "license": args.license,
                "origin_um": args.origin_um, "rotation_deg": args.rotation_deg,
                "materials": materials, "faces": faces}
    data = json.dumps(manifest, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode("utf-8")
    if len(data) > 2 * 1024 * 1024:
        raise ValueError("converted model exceeds 2 MiB")
    with args.output.open("xb") as file:
        file.write(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--units", required=True, choices=("m", "mm", "um"), help="units after Blender import")
    parser.add_argument("--provenance", required=True, help="source document and revision")
    parser.add_argument("--license", required=True, help="license or redistribution terms")
    parser.add_argument("--origin-um", required=True, nargs=3, type=int)
    parser.add_argument("--rotation-deg", required=True, nargs=3, type=float)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    if not 0 < len(args.provenance.strip().encode()) <= 1024 or not 0 < len(args.license.strip().encode()) <= 256:
        parser.error("source and license must fit the V2 metadata limits")
    convert(args)


if __name__ == "__main__":
    main()
