# Makes hut.glb, the model that the editor's tests read: a hut 6 by 4 metres and 5 high, with brick walls (a picture), a red roof (a
# plain colour), a flag with a hole in its picture that is seen from both sides, and a simple shape for pods to run into.
#
#   blender --background --factory-startup --python hut.py
import os
import bpy

for thing in list(bpy.data.objects):
    bpy.data.objects.remove(thing)


def picture(name, wide, high, dot):
    image = bpy.data.images.new(name, wide, high, alpha=True)
    image.pixels = [c for y in range(high) for x in range(wide) for c in dot(x, y)]
    image.pack()
    return image


def material(name, colour=None, image=None, both=False):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    m.use_backface_culling = not both
    face = m.node_tree.nodes["Principled BSDF"]
    if colour:
        face.inputs["Base Color"].default_value = colour
    if image:
        node = m.node_tree.nodes.new("ShaderNodeTexImage")
        node.image = image
        m.node_tree.links.new(node.outputs["Color"], face.inputs["Base Color"])
        if both:
            m.node_tree.links.new(node.outputs["Alpha"], face.inputs["Alpha"])
            m.blend_method = "CLIP"
    return m


def thing(name, places, faces, uvs, m):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(places, [], faces)
    if uvs:
        layer = mesh.uv_layers.new()
        for corner, uv in zip(layer.data, uvs):
            corner.uv = uv
    if m:
        mesh.materials.append(m)
    o = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(o)
    return o


def brick(x, y):
    joint = y % 16 < 2 or (x + (y // 16 % 2) * 16) % 32 < 2
    return (0.75, 0.72, 0.65, 1.0) if joint else (0.6, 0.3 + 0.1 * ((x // 32 + y // 16) % 2), 0.2, 1.0)


def flag(x, y):
    hole = (x - 32) ** 2 + (y - 16) ** 2 < 64
    return (0.0, 0.0, 0.0, 0.0) if hole else (0.1, 0.2, 0.9, 1.0) if y < 16 else (0.95, 0.9, 0.1, 1.0)


bricks = material("bricks", image=picture("bricks", 128, 128, brick))
corners = [(-3, -2), (3, -2), (3, 2), (-3, 2)]
walls = [(x, y, z) for z in (0, 3) for x, y in corners]
sides = [(k, (k + 1) % 4, (k + 1) % 4 + 4, k + 4) for k in range(4)]
thing("walls", walls, sides, [uv for k in range(4) for uv in ((0, 0), (3 - k % 2, 0), (3 - k % 2, 1.5), (0, 1.5))], bricks)
eaves = [(x * 1.2, y * 1.2, 3) for x, y in corners] + [(0, 0, 5)]
thing("roof", eaves, [(0, 1, 4), (1, 2, 4), (2, 3, 4), (3, 0, 4), (3, 2, 1, 0)], None, material("red", colour=(0.5, 0.02, 0.02, 1.0)))
cloth = thing("flag", [(0, 0, 0), (2, 0, 0), (2, 0, 1), (0, 0, 1)], [(0, 1, 2, 3)], [(0, 0), (1, 0), (1, 1), (0, 1)], material("cloth", image=picture("cloth", 64, 32, flag), both=True))
# (Put in its place as an object, turned: the file says that apart from the places.)
cloth.location = (3.6, 0, 3)
cloth.rotation_euler = (0, 0, 1.5707963)
shape = walls[:4] + [(x, y, 4) for x, y in corners]
thing("solid walls", shape, sides + [(4, 5, 6, 7)], None, None)

bpy.ops.export_scene.gltf(filepath=os.path.join(os.path.dirname(os.path.abspath(__file__)), "hut.glb"), export_format="GLB")
