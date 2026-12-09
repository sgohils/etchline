"""Render standalone Etchline GLBs or comparison directories with Blender 3.3+."""

import argparse
import json
import math
import sys
import time
from pathlib import Path

import _cycles
import bpy
from mathutils import Matrix, Vector


PRESETS = {
    "draft": (1280, 960, 24),
    "studio": (2560, 1920, 96),
    "showcase": (3840, 2160, 160),
}

VIEWS = {
    "isometric": "Isometric",
    "top": "Top",
    "bottom": "Bottom",
    "front": "Front oblique",
    "rear": "Rear oblique",
    "low": "Low angle",
    "connector": "Connector",
    "macro": "Macro",
    "substrate": "Substrate",
    "copper": "Copper inspection",
}


def aim(obj, target):
    obj.rotation_euler = (target - obj.location).to_track_quat("-Z", "Y").to_euler()


def move_to(obj, collection):
    for current in list(obj.users_collection):
        current.objects.unlink(obj)
    collection.objects.link(obj)


def collection(scene, name):
    result = bpy.data.collections.new(name)
    scene.collection.children.link(result)
    return result


def localize_meshes(scene, meshes):
    groups = {}
    for obj in meshes:
        group = "Substrate" if obj.name == "Board" else "Surfaces and artwork"
        if "/body/" in obj.name or "/connector/" in obj.name:
            group = "Component assemblies"
        elif obj.data.users == 1:
            origin = sum((Vector(vertex) for vertex in obj.bound_box), Vector()) / 8
            obj.data.transform(Matrix.Translation(-origin))
            obj.matrix_world.translation = obj.matrix_world @ origin
        if group not in groups:
            groups[group] = collection(scene, group)
        move_to(obj, groups[group])


def glb_metadata(source):
    with source.open("rb") as file:
        header = file.read(20)
        return json.loads(file.read(int.from_bytes(header[12:16], "little")))


def scene_settings(source):
    report = source.with_suffix(".json")
    if report.is_file():
        return json.loads(report.read_text(encoding="utf-8"))
    return {}


def device(scene, request):
    scene.cycles.device = "CPU"
    if request == "cpu":
        return "CPU"
    prefs = bpy.context.preferences.addons["cycles"].preferences
    for backend in ("OPTIX", "CUDA", "HIP", "METAL", "ONEAPI"):
        try:
            prefs.compute_device_type = backend
            prefs.refresh_devices()
        except (TypeError, RuntimeError, AttributeError):
            continue
        candidates = [entry for entry in prefs.devices if entry.type == backend]
        if candidates:
            for entry in prefs.devices:
                entry.use = entry in candidates
            scene.cycles.device = "GPU"
            return backend
    return "CPU"


def studio_materials(meshes, scale):
    materials = {material for obj in meshes for material in obj.data.materials if material}
    for material in materials:
        if material.name not in {"Molded epoxy", "FR-4 glass epoxy", "Connector plastic"}:
            continue
        nodes = material.node_tree.nodes
        shader = next(node for node in nodes if node.type == "BSDF_PRINCIPLED")
        noise = nodes.new("ShaderNodeTexNoise")
        noise.name = "Fine surface grain"
        noise.inputs["Scale"].default_value = 780
        noise.inputs["Detail"].default_value = 2.0
        bump = nodes.new("ShaderNodeBump")
        bump.inputs["Strength"].default_value = 0.13
        bump.inputs["Distance"].default_value = min(0.005, scale * 0.00008)
        material.node_tree.links.new(noise.outputs["Fac"], bump.inputs["Height"])
        material.node_tree.links.new(bump.outputs["Normal"], shader.inputs["Normal"])


def camera_for(source, scene, points, center, scale, aspect, name, cameras):
    scene_cameras = [obj for obj in scene.objects if obj.type == "CAMERA"]
    for camera in scene_cameras:
        camera.location *= 1000
        move_to(camera, cameras)
    aliases = {"Isometric": "Assembled top", "Bottom": "Assembled bottom"}
    camera = next((obj for obj in scene_cameras if obj.name == name), None)
    if camera is None:
        camera = next((obj for obj in scene_cameras if obj.name == aliases.get(name)), None)
    if camera is None:
        camera = bpy.data.objects.new(name, bpy.data.cameras.new(name))
        cameras.objects.link(camera)
        bottom = name == "Bottom"
        camera.location = center + scale * Vector((0.52, -0.76, -1 if bottom else 1))
        aim(camera, center)
    camera.data.type = "ORTHO"
    if name in {"Connector", "Macro"} and camera in scene_cameras:
        doc = glb_metadata(source)
        projection = next(item["orthographic"] for item in doc["cameras"] if item["name"] == camera.name)
        width = 2000 * max(projection["xmag"], projection["ymag"] * aspect)
        camera.data.ortho_scale = width / min(aspect, 1.0)
    else:
        bpy.context.view_layer.update()
        rotation = camera.matrix_world.to_quaternion()
        right, up = (rotation @ Vector(v) for v in [(1, 0, 0), (0, 1, 0)])
        width = 2.22 * max(max(abs((p - center).dot(right)) for p in points),
                           aspect * max(abs((p - center).dot(up)) for p in points))
        camera.data.ortho_scale = width / min(aspect, 1.0)
    camera.data.clip_start = scale * 0.001
    camera.data.clip_end = scale * 20
    return camera


def render(source, output, args, camera_override=None):
    started = time.perf_counter()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(source))
    scene = bpy.context.scene
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 0.001
    scene.unit_settings.length_unit = "MILLIMETERS"
    meshes = [obj for obj in scene.objects if obj.type == "MESH"]
    if not meshes:
        raise ValueError("The GLB has no renderable geometry")
    for obj in meshes:
        obj.location *= 1000
        obj.scale *= 1000
    bpy.context.view_layer.update()
    localize_meshes(scene, meshes)
    bpy.context.view_layer.update()
    points = [obj.matrix_world @ Vector(corner) for obj in meshes for corner in obj.bound_box]
    lo = Vector(tuple(min(p[i] for p in points) for i in range(3)))
    hi = Vector(tuple(max(p[i] for p in points) for i in range(3)))
    center = (lo + hi) / 2
    scale = max(hi[i] - lo[i] for i in range(3))
    studio_materials(meshes, scale)

    report = scene_settings(source)
    width, height, samples = PRESETS[args.preset]
    if args.resolution:
        width, height = args.resolution
    elif report.get("settings", {}).get("width"):
        width, height = (report["settings"][axis] for axis in ("width", "height"))
    samples = args.samples or samples
    name = camera_override or VIEWS.get(args.view) or report.get("camera", "Isometric")
    transparent = args.transparent or report.get("settings", {}).get("transparent", False)
    if transparent and args.format == "JPEG":
        raise ValueError("JPEG does not support transparency")
    camera = camera_for(source, scene, points, center, scale, width / height, name,
                        collection(scene, "Cameras"))
    scene.camera = camera
    bottom = camera.location.z < center.z
    lighting = collection(scene, "Studio lighting")
    if not transparent:
        ground_z = hi.z + scale * 0.011 if bottom else lo.z - scale * 0.011
        bpy.ops.mesh.primitive_plane_add(size=scale * 120, location=(center.x, center.y, ground_z))
        ground = bpy.data.materials.new("Neutral studio surface")
        ground.diffuse_color = (0.19, 0.19, 0.19, 1) if args.background == "gray" else (0.58, 0.58, 0.58, 1)
        bpy.context.object.data.materials.append(ground)
        move_to(bpy.context.object, lighting)
    sign = -1 if bottom else 1
    for label, offset, power, size in (
        ("Key softbox", (-0.76, -0.78, 1.42), 28.0, 1.19),
        ("Fill softbox", (1.05, -0.24, 0.82), 13.0, 1.08),
        ("Edge softbox", (-0.11, 0.93, 0.72), 19.0, 0.93),
    ):
        light = bpy.data.lights.new(label, "AREA")
        light.energy, light.shape, light.size = power * scale**2, "DISK", size * scale
        obj = bpy.data.objects.new(label, light)
        lighting.objects.link(obj)
        obj.location = center + scale * Vector((offset[0], offset[1], offset[2] * sign))
        aim(obj, center)
    scene.world = bpy.data.worlds.new("Studio")
    scene.world.use_nodes = True
    nodes = scene.world.node_tree.nodes
    background = nodes.get("Background")
    background.inputs["Color"].default_value = (0.48, 0.48, 0.48, 1.0)
    background.inputs["Strength"].default_value = 0.36
    if args.hdri:
        environment = nodes.new("ShaderNodeTexEnvironment")
        environment.image = bpy.data.images.load(str(args.hdri.resolve()), check_existing=True)
        environment.image.pack()
        scene.world.node_tree.links.new(environment.outputs["Color"], background.inputs["Color"])
    scene.render.engine = "CYCLES"
    used_device = device(scene, args.device)
    scene.cycles.samples = samples
    scene.cycles.use_adaptive_sampling = True
    scene.cycles.adaptive_threshold = 0.025
    scene.cycles.use_denoising = bool(getattr(_cycles, "with_openimagedenoise", False))
    scene.cycles.seed = 0
    scene.cycles.caustics_reflective = False
    scene.cycles.caustics_refractive = False
    scene.cycles.max_bounces = 6
    scene.cycles.glossy_bounces = 3
    scene.cycles.transmission_bounces = 6
    scene.render.resolution_x, scene.render.resolution_y = width, height
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = transparent
    scene.render.image_settings.file_format = args.format
    if args.format != "JPEG":
        scene.render.image_settings.color_mode = "RGBA" if transparent else "RGB"
    scene.render.filepath = str(output)
    for transform in ("AgX", "Filmic"):
        try:
            scene.view_settings.view_transform = transform
            break
        except TypeError:
            continue
    if args.depth_of_field and name == "Macro":
        # Cycles depth of field requires a perspective camera.
        angle = math.radians(36)
        rotation = camera.matrix_world.to_quaternion()
        projection = next((item["orthographic"] for item in glb_metadata(source).get("cameras", [])
                           if item["name"] == camera.name), None)
        focus_depth = projection["zfar"] * 500 if projection else scale
        target = camera.location + rotation @ Vector((0, 0, -1)) * focus_depth
        camera.data.type = "PERSP"
        camera.data.angle = angle
        distance = camera.data.ortho_scale / (2 * math.tan(angle / 2))
        camera.location = target + rotation @ Vector((0, 0, distance))
        camera.data.dof.use_dof = True
        camera.data.dof.focus_distance = distance
        camera.data.dof.aperture_fstop = 16

    if args.blend:
        bpy.ops.wm.save_as_mainfile(filepath=str(args.blend.resolve()))
    if not args.scene_only:
        try:
            bpy.ops.render.render(write_still=True)
        except RuntimeError:
            if used_device == "CPU":
                raise
            used_device = "CPU"
            scene.cycles.device = used_device
            bpy.ops.render.render(write_still=True)
    print("VISUAL " + json.dumps({
        "source": str(source), "output": str(output) if not args.scene_only else None,
        "blend": str(args.blend.resolve()) if args.blend else None, "camera": name,
        "width": width, "height": height, "samples": samples, "device": used_device,
        "denoising": scene.cycles.use_denoising, "seconds": round(time.perf_counter() - started, 2),
    }), flush=True)


def resolution(value):
    try:
        width, height = map(int, value.lower().split("x"))
        if 64 <= width <= 7680 and 64 <= height <= 7680:
            return width, height
    except ValueError:
        pass
    raise argparse.ArgumentTypeError("enter WIDTHxHEIGHT with each axis between 64 and 7680")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("builds", nargs="*", default=["before", "after"])
    parser.add_argument("--output", type=Path)
    parser.add_argument("--preset", choices=PRESETS, default="draft")
    parser.add_argument("--resolution", type=resolution)
    parser.add_argument("--samples", type=int, choices=range(1, 1025), metavar="1–1024")
    parser.add_argument("--device", choices=["auto", "cpu", "gpu"], default="auto")
    parser.add_argument("--background", choices=["gray", "white"], default="gray")
    parser.add_argument("--view", choices=VIEWS)
    parser.add_argument("--transparent", action="store_true")
    parser.add_argument("--format", choices=["PNG", "OPEN_EXR", "JPEG"], default="PNG")
    parser.add_argument("--hdri", type=Path)
    parser.add_argument("--depth-of-field", action="store_true")
    parser.add_argument("--blend", type=Path)
    parser.add_argument("--scene-only", action="store_true")
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    source = args.source.resolve()
    if args.scene_only and not args.blend:
        parser.error("--scene-only requires --blend")
    if args.transparent and args.format == "JPEG":
        parser.error("JPEG does not support transparency")
    extension = {"PNG": "png", "OPEN_EXR": "exr", "JPEG": "jpg"}[args.format]
    if source.is_file():
        output = args.output.resolve() if args.output else source.with_suffix(f".{extension}")
        render(source, output, args)
    else:
        if args.blend or args.output:
            parser.error("--blend and --output require one GLB input")
        for build in args.builds:
            for glb in sorted((source / build).glob("*/*.glb")):
                render(glb, glb.with_name(f"assembled.{extension}"), args)
                if glb.parent.name in {"led", "double-sided"}:
                    render(glb, glb.with_name(f"assembled-bottom.{extension}"), args, "Bottom")


if __name__ == "__main__":
    main()
