"""Render Etchline GLB comparison artifacts with Blender 3.3+."""

import json
import sys
import time
from pathlib import Path

import bpy
from mathutils import Vector


def aim(obj, target):
    obj.rotation_euler = (target - obj.location).to_track_quat("-Z", "Y").to_euler()


def render(source, output, bottom=False):
    start = time.perf_counter()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(source))
    scene = bpy.context.scene
    meshes = [obj for obj in scene.objects if obj.type == "MESH"]
    for obj in meshes:
        obj.location *= 1000
        obj.scale *= 1000
    bpy.context.view_layer.update()
    points = [obj.matrix_world @ Vector(corner) for obj in meshes for corner in obj.bound_box]
    lo = Vector(tuple(min(p[i] for p in points) for i in range(3)))
    hi = Vector(tuple(max(p[i] for p in points) for i in range(3)))
    center = (lo + hi) / 2
    view = "Assembled bottom" if bottom else "Assembled top"
    camera = next((obj for obj in scene.objects if obj.type == "CAMERA" and obj.name == view), None)
    if camera is None:
        # The baseline GLB contains no camera. Use its gallery-style angle.
        bpy.ops.object.camera_add(location=center + Vector((28, -50, 88)))
        camera = bpy.context.object
        aim(camera, center)
        camera.data.type = "ORTHO"
        right, up = (camera.rotation_euler.to_matrix() @ Vector(v) for v in [(1, 0, 0), (0, 1, 0)])
        camera.data.ortho_scale = 2.28 * max(
            max(abs((p - center).dot(right)) for p in points),
            max(abs((p - center).dot(up)) for p in points) / 0.75,
        )
    else:
        camera.location *= 1000
        # Blender 3.3 can import the camera transform while using a default
        # orthographic scale. Read the exported view width directly.
        contents = source.read_bytes()
        length = int.from_bytes(contents[12:16], "little")
        cameras = json.loads(contents[20:20 + length])["cameras"]
        projection = next(item["orthographic"] for item in cameras if item["name"] == view)
        camera.data.type = "ORTHO"
        camera.data.ortho_scale = 2000 * projection["xmag"]
    camera.data.clip_end = 1000
    scene.camera = camera

    ground_z = hi.z + 0.5 if bottom else lo.z - 0.5
    bpy.ops.mesh.primitive_plane_add(size=500, location=(center.x, center.y, ground_z))
    ground = bpy.data.materials.new("Studio background")
    ground.diffuse_color = (0.16, 0.18, 0.21, 1)
    bpy.context.object.data.materials.append(ground)
    sign = -1 if bottom else 1
    for name, offset, energy, size in [
        ("Key", (-31, -25, 60), 55000, 48),
        ("Fill", (45, -1, 45), 23000, 32),
        ("Rim", (-8, 46, 45), 36000, 36),
    ]:
        light = bpy.data.lights.new(name, "AREA")
        light.energy, light.shape, light.size = energy, "DISK", size
        obj = bpy.data.objects.new(name, light)
        scene.collection.objects.link(obj)
        obj.location = center + Vector((offset[0], offset[1], offset[2] * sign))
        aim(obj, center)
    scene.world = bpy.data.worlds.new("Studio")
    scene.world.use_nodes = True
    scene.world.node_tree.nodes.get("Background").inputs["Strength"].default_value = 0.38
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 12
    scene.cycles.use_denoising = True
    scene.render.resolution_x, scene.render.resolution_y = 1024, 768
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = str(output)
    bpy.ops.render.render(write_still=True)
    print(f"VISUAL {source.parent.parent.name}/{source.parent.name}/{output.name} {time.perf_counter() - start:.2f}s")


if __name__ == "__main__":
    args = sys.argv[sys.argv.index("--") + 1:]
    root = Path(args[0]).resolve()
    for build in (args[1:] or ("before", "after")):
        for source in sorted((root / build).glob("*/*.glb")):
            render(source, source.with_name("assembled.png"))
            if source.parent.name == "led" and build == "after":
                render(source, source.with_name("assembled-bottom.png"), bottom=True)
