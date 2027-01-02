// Evaluated scene import. The XML holds Cycles socket values, never executable code.
// Large geometry arrays follow it in triangle-corner order.
#pragma once
#include "channel.h"
#include "graph/node_xml.h"
#include "scene/background.h"
#include "scene/camera.h"
#include "scene/integrator.h"
#include "scene/light.h"
#include "scene/mesh.h"
#include "scene/object.h"
#include "scene/scene.h"
#include "scene/shader_graph.h"
#include "scene/shader_nodes.h"
#include <filesystem>
#include <fstream>
#include <array>
#include <map>
#include <memory>

namespace rim::scene_io {
using namespace ccl;
namespace fs = std::filesystem;

inline void properties(Node *node, xml_node attrs)
{
  for (auto a : attrs.attributes()) {
    const auto *socket = node->type->find_input(ustring(a.name()));
    if (!socket || socket->type == SocketType::NODE || socket->type == SocketType::NODE_ARRAY ||
        (socket->flags & SocketType::INTERNAL) ||
        (socket->type == SocketType::ENUM && !socket->enum_values->exists(ustring(a.value())))) {
      throw std::runtime_error(std::string(node->type->name.c_str()) + ": invalid " + a.name() +
                               "=" + a.value());
    }
  }
  XMLReader reader;
  xml_read_node(reader, node, attrs);
}

template<class T> T *socket(ccl::unique_ptr_vector<T> &sockets, const char *name)
{
  for (T *s : sockets) {
    if (s->socket_type.name == name || s->socket_type.ui_name == name) {
      return s;
    }
  }
  throw std::runtime_error(std::string("Unknown shader socket: ") + name);
}

using Tint = std::array<float, 3>;

inline void graph(Scene *scene, Shader *shader, xml_node description, const fs::path &base,
                  const Tint *tint = nullptr)
{
  auto tree = ccl::make_unique<ShaderGraph>();
  std::vector<ShaderNode *> nodes{tree->output()};
  properties(shader, description.child("settings"));
  for (auto n : description.children("node")) {
    const NodeType *type = NodeType::find(ustring(n.attribute("type").value()));
    if (!type || type->type != NodeType::SHADER || !type->create || type == tree->output()->type) {
      throw std::runtime_error(std::string("Unknown shader type: ") + n.attribute("type").value());
    }
    auto *node = tree->create_node(type);
    // Stage resolved filenames and socket constants separately. The source
    // tree is also the template for later color edits and restoring a tint.
    xml_document scratch;
    auto values = scratch.append_child("values");
    for (auto attr : n.child("values").attributes()) {
      values.append_attribute(attr.name()).set_value(attr.value());
    }
    for (auto constant : n.children("input")) {
      const auto *in = socket<ShaderInput>(node->inputs, constant.attribute("socket").value());
      values.append_attribute(in->socket_type.name.c_str()).set_value(constant.attribute("value").value());
    }
    if (auto file = values.attribute("filename")) {
      const auto relative = fs::u8path(file.value());
      require(relative.parent_path() == "textures" && relative.has_filename() &&
              relative.filename() != "..", "invalid relative texture");
      const auto path = fs::canonical(base / relative);
      require(path.parent_path() == base / "textures" && fs::is_regular_file(path),
              "missing texture");
      const auto utf8 = path.generic_u8string();
      file.set_value(reinterpret_cast<const char *>(utf8.c_str()));
    }
    properties(node, values);
    if (tint && description.attribute("base").as_uint() == nodes.size()) {
      const auto rgb = make_float3((*tint)[0], (*tint)[1], (*tint)[2]);
      if (auto *constant = dynamic_cast<ColorNode *>(node)) {
        constant->set_value(rgb);
      }
      else if (auto *surface = dynamic_cast<PrincipledBsdfNode *>(node)) {
        surface->set_base_color(rgb);
      }
      else {
        throw std::runtime_error("invalid base color control");
      }
    }
    nodes.push_back(node);
  }
  for (auto edge : description.children("link")) {
    const auto from = edge.attribute("from").as_uint(), to = edge.attribute("to").as_uint();
    require(from && from < nodes.size() && to < nodes.size() && (!to || from < to),
            "bad shader node order");
    auto *out = socket<ShaderOutput>(nodes[from]->outputs, edge.attribute("out").value());
    auto *in = socket<ShaderInput>(nodes[to]->inputs, edge.attribute("in").value());
    require(!in->link, "duplicate shader input");
    tree->connect(out, in);
    require(in->link, "incompatible shader sockets");
  }
  shader->set_graph(std::move(tree));
  shader->tag_update(scene);
}

// Cycles simplifies its graphs during compilation. Keep the original description
// for each editable shader, never a pointer into an optimized graph.
struct Materials {
  struct Entry {
    Shader *shader;
    xml_node source;
  };
  fs::path folder;
  xml_document originals;
  std::map<std::string, Entry> entries;
  std::map<std::string, Tint> active;

  void update(Scene *scene, Reader &reader)
  {
    std::map<std::string, Tint> next;
    const auto count = reader.count(65536);
    for (uint32_t i = 0; i < count; ++i) {
      const auto name = reader.path();
      const Tint tint{reader.number(), reader.number(), reader.number()};
      require(next.emplace(name, tint).second, "duplicate material override");
    }
    for (const auto &[name, entry] : entries) {
      auto before = active.find(name), after = next.find(name);
      if (before == active.end() ? after == next.end() :
          after != next.end() && before->second == after->second) {
        continue;
      }
      graph(scene, entry.shader, entry.source, folder,
            after == next.end() ? nullptr : &after->second);
    }
    active = std::move(next);
  }
};

inline float3 vector3(Reader &r)
{
  const float x = r.number(), y = r.number(), z = r.number();
  return make_float3(x, y, z);
}

inline Mesh *geometry(Scene *scene, Reader &r, const std::vector<Shader *> &materials)
{
  auto *mesh = scene->create_node<Mesh>();
  const auto slots = r.count(65536);
  require(slots && !materials.empty(), "mesh without material slots");
  ccl::array<Node *> shaders;
  for (uint32_t i = 0; i < slots; ++i) {
    shaders.push_back_slow(materials[r.count(uint32_t(materials.size() - 1))]);
  }
  mesh->set_used_shaders(shaders);
  const int verts = int(r.count(16000000)), faces = int(r.count(32000000));
  const int corners = 3 * faces;
  require(verts && faces && size_t(verts) * 24 + size_t(faces) * 56 <= r.data.size() - r.offset,
          "invalid mesh array sizes");
  mesh->resize_mesh(verts, faces);
  auto *p = mesh->get_position_for_write();
  auto *generated = mesh->attributes.add(ATTR_STD_GENERATED)->data_for_write<packed_float3>();
  for (int i = 0; i < verts; ++i) {
    p[i] = vector3(r);
  }
  for (int i = 0; i < verts; ++i) {
    generated[i] = vector3(r);
  }
  auto *tris = mesh->get_triangles().data();
  for (int i = 0; i < corners; ++i) {
    tris[i] = int(r.count(verts - 1));
  }
  auto *normal = mesh->attributes.add(ATTR_STD_CORNER_NORMAL)->data_for_write<packed_normal>();
  for (int i = 0; i < corners; ++i) {
    normal[i] = packed_normal(vector3(r));
  }
  for (int i = 0; i < faces; ++i) {
    mesh->get_shader()[i] = int(r.count(slots - 1));
  }
  for (int i = 0; i < faces; ++i) {
    mesh->get_smooth()[i] = r.count(1) != 0;
  }
  const auto layers = r.count(16);
  for (uint32_t layer = 0; layer < layers; ++layer) {
    const ustring name(r.path().c_str());
    auto *uv = layer == 0 ? mesh->attributes.add(ATTR_STD_UV, name) :
                            mesh->attributes.add(name, TypeFloat2, ATTR_ELEMENT_CORNER);
    auto *values = uv->data_for_write<float2>();
    for (int i = 0; i < corners; ++i) {
      const float u = r.number(), v = r.number();
      values[i] = make_float2(u, v);
    }
  }
  const auto fields = r.count(256);
  for (uint32_t i = 0; i < fields; ++i) {
    const ustring name(r.path().c_str());
    const auto domain = r.count(2);
    const auto element = domain == 0 ? ATTR_ELEMENT_VERTEX :
                         domain == 1 ? ATTR_ELEMENT_CORNER : ATTR_ELEMENT_FACE;
    require(!mesh->attributes.find(name), "duplicate mesh attribute");
    auto *values = mesh->attributes.add(name, TypeFloat, element)->data_for_write<float>();
    const int length = domain == 0 ? verts : domain == 1 ? corners : faces;
    for (int j = 0; j < length; ++j) {
      values[j] = r.number();
    }
  }
  mesh->tag_triangles_modified();
  mesh->tag_shader_modified();
  mesh->tag_smooth_modified();
  return mesh;
}

inline void load(Scene *scene, const std::string &path, Materials &materials)
{
  const auto file = fs::canonical(fs::u8path(path));
  require(file.extension() == ".rim" && fs::is_regular_file(file), "expected local .rim scene");
  const auto size = fs::file_size(file);
  require(size >= 8 && size <= (size_t(2) << 30), "invalid scene size");
  std::ifstream input(file, std::ios::binary);
  const auto data = std::make_unique_for_overwrite<uint8_t[]>(size);
  require(bool(input.read(reinterpret_cast<char *>(data.get()), size)), "short scene file");
  Reader r{{data.get(), size}};
  require(r.get<uint32_t>() == 0x31435352, "expected RSC1");
  const auto length = r.count(64 << 20);
  require(length <= size - r.offset, "short scene description");
  require(bool(materials.originals.load_buffer(data.get() + r.offset, length)),
          "invalid scene description");
  r.offset += length;
  const auto root = materials.originals.child("scene");
  require(root.child("camera") && root.child("world"), "incomplete scene");
  properties(scene->camera, root.child("camera"));
  properties(scene->integrator, root.child("integrator"));
  properties(scene->background, root.child("background"));
  graph(scene, scene->default_background, root.child("world"), file.parent_path());
  materials.folder = file.parent_path();
  std::vector<Shader *> shaders;
  for (auto material : root.children("shader")) {
    auto *s = scene->create_node<Shader>();
    if (material.attribute("name") && material.attribute("base")) {
      materials.entries.emplace(material.attribute("name").value(),
          Materials::Entry{s, material});
    }
    graph(scene, s, material, file.parent_path());
    shaders.push_back(s);
  }
  std::vector<Mesh *> meshes;
  const auto count = r.count(100000);
  for (uint32_t i = 0; i < count; ++i) {
    meshes.push_back(geometry(scene, r, shaders));
  }
  require(r.offset == size, "trailing geometry data");
  for (auto instance : root.children("instance")) {
    auto *object = scene->create_node<Object>();
    object->set_geometry(meshes.at(instance.attribute("mesh").as_uint()));
    properties(object, instance.child("object"));
    object->tag_update(scene);
  }
  for (auto lamp : root.children("lamp")) {
    Light *light = nullptr;
    switch (lamp.attribute("type").as_int(-1)) {
      case 0: light = scene->create_node<PointLight>(); break;
      case 1: light = scene->create_node<SpotLight>(); break;
      case 2: light = scene->create_node<SunLight>(); break;
      case 3: light = scene->create_node<AreaLight>(); break;
      default: throw std::runtime_error("unknown light type");
    }
    ccl::array<Node *> binding;
    binding.push_back_slow(lamp.attribute("shader") ?
                              shaders.at(lamp.attribute("shader").as_uint()) :
                              scene->default_light);
    light->set_used_shaders(binding);
    properties(light, lamp.child("light"));
    auto *object = scene->create_node<Object>();
    object->set_geometry(light);
    properties(object, lamp.child("object"));
    light->tag_update(scene);
    object->tag_update(scene);
  }
}
}  // namespace rim::scene_io
