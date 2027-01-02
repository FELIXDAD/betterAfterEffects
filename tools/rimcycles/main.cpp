// Standalone Cycles 5.3 host. All scene values are supplied by the editor.
#include "channel.h"
#include "scene_io.h"
#include "playback.h"
#include <cstdlib>
#include <optional>
#include "device/device.h"
#include "scene/background.h"
#include "scene/camera.h"
#include "scene/integrator.h"
#include "scene/light.h"
#include "scene/mesh.h"
#include "scene/object.h"
#include "scene/pass.h"
#include "scene/scene.h"
#include "scene/shader_graph.h"
#include "scene/shader_nodes.h"
#include "session/buffers.h"
#include "session/output_driver.h"
#include "session/session.h"
#include "util/log.h"
#include "util/path.h"
#include "util/transform.h"

namespace rim {
using namespace ccl;

static float3 rgb(Reader &r)
{
  const float x = r.number(), y = r.number(), z = r.number();
  return make_float3(x, y, z);
}

static Transform matrix(Reader &r)
{
  float a[12];
  for (auto &v : a) {
    v = r.number();
  }
  return make_transform(a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7],
                        a[8], a[9], a[10], a[11]);
}

static void bind_shader(Geometry *geometry, Shader *shader)
{
  ccl::array<Node *> shaders;
  shaders.push_back_slow(shader);
  geometry->set_used_shaders(shaders);
}

static void surface(Scene *scene, Shader *shader, ccl::unique_ptr<ShaderGraph> graph,
                    ShaderOutput *output)
{
  graph->connect(output, graph->output()->input("Surface"));
  shader->set_graph(std::move(graph));
  shader->tag_update(scene);
}

static void material(Reader &r, Scene *scene, Shader *shader)
{
  auto graph = ccl::make_unique<ShaderGraph>();
  auto *node = graph->create_node<PrincipledBsdfNode>();
  node->set_base_color(rgb(r));
  node->set_alpha(r.number());
  node->set_metallic(r.number());
  node->set_roughness(r.number());
  node->set_transmission_weight(r.number());
  node->set_ior(r.number());
  node->set_emission_color(rgb(r));
  node->set_emission_strength(1.f);
  surface(scene, shader, std::move(graph), node->output("BSDF"));
}

static void world(Reader &r, Scene *scene)
{
  auto graph = ccl::make_unique<ShaderGraph>();
  auto *node = graph->create_node<BackgroundNode>();
  node->set_color(rgb(r));
  node->set_strength(1.f);
  scene->background->set_transparent(r.count(1) != 0);
  const auto file = r.path();
  if (!file.empty()) {
    auto *env = graph->create_node<EnvironmentTextureNode>();
    env->set_filename(ustring(file.c_str()));
    graph->connect(env->output("Color"), node->input("Color"));
  }
  surface(scene, scene->default_background, std::move(graph), node->output("Background"));
  scene->background->tag_update(scene);
}

static Mesh *read_mesh(Reader &r, Scene *scene, const std::vector<Shader *> &shaders)
{
  const auto shader = r.get<uint32_t>();
  const int verts = int(r.count(16000000)), faces = int(r.count(32000000));
  require(shader < shaders.size() && verts && faces &&
          size_t(verts) * 24 + size_t(faces) * 12 <= r.data.size() - r.offset,
          "invalid mesh");
  auto *mesh = scene->create_node<Mesh>();
  bind_shader(mesh, shaders[shader]);
  mesh->resize_mesh(verts, faces);
  auto *positions = mesh->get_position_for_write();
  for (int i = 0; i < verts; ++i) {
    positions[i] = rgb(r);
  }
  auto *normal = mesh->attributes.add(ATTR_STD_VERTEX_NORMAL)->data_for_write<packed_normal>();
  for (int i = 0; i < verts; ++i) {
    normal[i] = packed_normal(rgb(r));
  }
  auto *indices = mesh->get_triangles().data();
  for (int i = 0; i < faces * 3; ++i) {
    indices[i] = int(r.count(verts - 1));
  }
  std::ranges::fill(mesh->get_smooth(), true);
  std::ranges::fill(mesh->get_shader(), 0);
  mesh->tag_triangles_modified();
  mesh->tag_shader_modified();
  mesh->tag_smooth_modified();
  return mesh;
}

struct Lamp {
  uint32_t type;
  Light *light;
  Object *object;

  Lamp(Scene *scene, uint32_t kind) : type(kind)
  {
    switch (kind) {
      case 0: light = scene->create_node<PointLight>(); break;
      case 1: light = scene->create_node<SpotLight>(); break;
      case 2: light = scene->create_node<SunLight>(); break;
      default: light = scene->create_node<AreaLight>(); break;
    }
    bind_shader(light, scene->default_light);
    light->set_normalize(true);
    object = scene->create_node<Object>();
    object->set_geometry(light);
    object->set_visibility(PATH_RAY_VISIBILITY_ALL & ~PATH_RAY_VISIBILITY_CAMERA);
  }

  void update(Reader &r, Scene *scene)
  {
    object->set_tfm(matrix(r));
    light->set_strength(rgb(r));
    const auto width = r.number(), height = r.number(), angle = r.number(), smooth = r.number();
    if (type <= 1) {
      static_cast<PointLight *>(light)->set_radius(width);
      if (type == 1) {
        auto *spot = static_cast<SpotLight *>(light);
        spot->set_angle(angle);
        spot->set_smooth(smooth);
      }
    }
    else if (type == 2) {
      static_cast<SunLight *>(light)->set_angle(angle);
    }
    else {
      auto *area = static_cast<AreaLight *>(light);
      area->set_sizeu(width);
      area->set_sizev(height);
    }
    light->tag_update(scene);
    object->tag_update(scene);
  }
};

struct Output final : OutputDriver {
  Channel &channel;
  Session &session;
  uint32_t id = 0, samples = 0;
  bool final_only = false, delivered = false, playback = false;
  std::vector<float> pass;

  Output(Channel &channel, Session &session) : channel(channel), session(session) {}

  bool send(const Tile &tile, bool final)
  {
    // Cycles may issue a display update after writing the final tile.
    if (playback || delivered || !channel.active(id) || (!final && final_only)) {
      return false;
    }
    const size_t row = size_t(tile.size.x) * 4;
    const size_t count = row * size_t(tile.size.y);
    if (!count || count > channel.map.capacity / sizeof(float)) {
      return false;
    }
    pass.resize(count);
    if (!tile.get_pass_pixels("combined", 4, pass.data()) || !channel.claim(id, final)) {
      return false;
    }
    for (int y = 0; y < tile.size.y; ++y) {
      std::memcpy(channel.map.pixels + y * row, pass.data() + (tile.size.y - 1 - y) * row,
                  row * sizeof(float));
    }
    const auto spp = final ? samples : uint32_t(std::max(1, session.progress.get_current_sample()));
    channel.send("RIM1 FRAME %u %u %d\n", id, spp, int(final));
    delivered = final;
    return true;
  }
  bool update_render_tile(const Tile &tile) override { return send(tile, false); }
  void write_render_tile(const Tile &tile) override { send(tile, true); }
};

class Engine {
  Channel &channel;
  SessionParams params;
  ccl::unique_ptr<Session> session;
  Output *output = nullptr;
  PlaybackDisplay *display = nullptr;
  std::optional<Sampling> sampling;
  std::optional<scene_io::Materials> materials;
  bool imported = false;
  std::vector<Shader *> shaders;
  std::vector<std::array<float, 11>> surfaces;
  std::vector<Mesh *> meshes;
  std::vector<Object *> objects;
  std::vector<Lamp> lights;

  void create()
  {
    shaders.clear();
    surfaces.clear();
    meshes.clear();
    objects.clear();
    lights.clear();
    display = nullptr;
    materials.reset();
    session.reset();
    session = ccl::make_unique<Session>(params, SceneParams());
    auto driver = ccl::make_unique<Output>(channel, *session);
    output = driver.get();
    session->set_output_driver(std::move(driver));
    session->progress.set_cancel_callback([this] {
      if (!channel.active(output->id)) {
        session->progress.set_cancel("superseded");
      }
    });
    Scene *scene = session->scene.get();
    auto *pass = scene->create_node<Pass>();
    pass->set_type(PASS_COMBINED);
    pass->set_name(ustring("combined"));
    scene->integrator->set_max_bounce(8);
    scene->integrator->set_max_transmission_bounce(8);
    scene->integrator->set_use_adaptive_sampling(false);
    scene->integrator->set_sample_clamp_indirect(8.f);
    auto graph = ccl::make_unique<ShaderGraph>();
    auto *emission = graph->create_node<EmissionNode>();
    emission->set_color(make_float3(1.f, 1.f, 1.f));
    emission->set_strength(1.f);
    surface(scene, scene->default_light, std::move(graph), emission->output("Emission"));
    auto *sky = scene->create_node<BackgroundLight>();
    bind_shader(sky, scene->default_background);
    scene->create_node<Object>()->set_geometry(sky);
  }

 public:
  Engine(Channel &pipe, const std::string &device) : channel(pipe)
  {
    for (const auto kind : {DEVICE_METAL, DEVICE_OPTIX, DEVICE_CUDA, DEVICE_CPU}) {
      if (device != "AUTO" && device != Device::string_from_type(kind)) {
        continue;
      }
      const auto devices = Device::available_devices(DEVICE_MASK(kind));
      if (!devices.empty()) {
        params.device = devices.front();
        params.denoise_device = params.device;
        params.background = true;
        params.use_auto_tile = false;
        params.use_resolution_divider = false;
        params.threads = int(std::clamp(std::thread::hardware_concurrency() / 2, 1u, 12u));
        channel.send("RIM1 READY %s 4095\n", Device::string_from_type(kind).c_str());
        return;
      }
    }
    throw std::runtime_error("device unavailable");
  }

  void render(Reader r)
  {
    const auto flags = r.count(4095), id = r.get<uint32_t>();
    const int width = int(r.count(16384)), height = int(r.count(16384));
    params.samples = int(r.count(65536));
    const bool playback = (flags & 1024) != 0;
    require(!playback || (flags & 64), "playback requires final-only frames");
    const auto stride = playback ? 8 : 16;
    require(width && height && params.samples && size_t(width) * height * stride <= channel.map.capacity,
            "invalid resolution or samples");
    const bool load_scene = (flags & 128) != 0;
    const bool fresh = (flags & 63) == 63 || load_scene;
    require(!(load_scene || (!fresh && imported)) || !(flags & 62),
            "imported scenes only accept camera updates");
    require(fresh || (session && !(flags & 8)), "expected full scene");
    if (fresh) {
      create();
      imported = load_scene;
    }
    Scene *scene = session->scene.get();
    if (load_scene) {
      scene_io::load(scene, r.path(), materials.emplace());
    }
    if (fresh) {
      sampling.emplace(*scene->integrator);
    }
    if (playback != bool(display)) {
      if (playback) {
        auto driver = ccl::make_unique<PlaybackDisplay>(channel);
        display = driver.get();
        session->set_display_driver(std::move(driver));
      }
      else {
        session->set_display_driver(nullptr);
        display = nullptr;
      }
      sampling->apply(*scene->integrator, playback);
    }
    scene->integrator->set_use_denoise((flags & 256) != 0);
    const bool optix = params.device.type == DEVICE_OPTIX &&
                       (params.device.denoisers & DENOISER_OPTIX);
    scene->integrator->set_denoiser_type(optix ? DENOISER_OPTIX : DENOISER_OPENIMAGEDENOISE);
    scene->integrator->set_denoise_use_gpu(optix);
    scene->integrator->set_denoiser_passes(optix ? DENOISER_PASS_ALBEDO :
        DENOISER_PASS_ALBEDO | DENOISER_PASS_NORMAL);
    output->id = id;
    output->samples = params.samples;
    output->final_only = (flags & 64) != 0;
    output->playback = playback;
    output->delivered = false;
    auto *camera = scene->camera;
    if (flags & 1) {
      camera->set_matrix(matrix(r));
      camera->set_camera_type(CAMERA_PERSPECTIVE);
      camera->set_fov(r.number());
      camera->set_nearclip(0.001f);
      camera->set_farclip(1.0e6f);
    }
    camera->set_full_width(width);
    camera->set_full_height(height);
    if (!imported || (flags & 1)) {
      camera->compute_auto_viewplane();
    }
    camera->need_flags_update = true;
    camera->need_device_update = true;
    if (flags & 512) {
      require(imported, "material overrides require an imported scene");
      materials->update(scene, r);
    }
    if (flags & 2048) {
      require(imported, "object overrides require an imported scene");
      materials->edit_objects(scene, r);
    }
    if (flags & 2) {
      world(r, scene);
    }
    if (flags & 4) {
      const auto count = r.count(100000);
      require(fresh || count == shaders.size(), "material layout changed");
      for (uint32_t i = 0; i < count; ++i) {
        // The GLB stream sends a complete table. Skip identical shaders even
        // when a neighbouring slot or a single object changed.
        const auto values = r.get<std::array<float, 11>>();
        if (fresh) {
          shaders.push_back(scene->create_node<Shader>());
          surfaces.emplace_back();
        }
        if (fresh || surfaces[i] != values) {
          surfaces[i] = values;
          Reader input{{reinterpret_cast<const uint8_t *>(values.data()), sizeof(values)}};
          material(input, scene, shaders[i]);
        }
      }
    }
    if (flags & 8) {
      const auto count = r.count(100000);
      for (uint32_t i = 0; i < count; ++i) {
        meshes.push_back(read_mesh(r, scene, shaders));
      }
    }
    if (flags & 16) {
      const auto count = r.count(1000000);
      require(fresh || count == objects.size(), "object layout changed");
      for (uint32_t i = 0; i < count; ++i) {
        const auto mesh = r.get<uint32_t>();
        require(mesh < meshes.size(), "invalid mesh reference");
        if (fresh) {
          objects.push_back(scene->create_node<Object>());
          objects.back()->set_geometry(meshes[mesh]);
        }
        const Transform tfm = matrix(r);
        if (fresh || !(objects[i]->get_tfm() == tfm)) {
          objects[i]->set_tfm(tfm);
          objects[i]->tag_update(scene);
        }
      }
    }
    if (flags & 32) {
      const auto count = r.count(4096);
      require(fresh || count == lights.size(), "light layout changed");
      for (uint32_t i = 0; i < count; ++i) {
        const auto kind = r.count(3);
        if (fresh) {
          lights.emplace_back(scene, kind);
        }
        require(lights[i].type == kind, "light type changed");
        lights[i].update(r, scene);
      }
    }
    require(r.offset == r.data.size(), "trailing scene bytes");
    if (!channel.active(id)) {
      return;
    }
    if (display) {
      if (!channel.wait_for_buffer(id)) {
        return;
      }
      display->width = width;
      display->height = height;
      display->ready = false;
    }
    BufferParams buffer;
    buffer.width = buffer.full_width = width;
    buffer.height = buffer.full_height = height;
    session->progress.reset();
    session->reset(params, buffer);
    channel.render(id, *session);
    if (session->progress.get_error()) {
      throw std::runtime_error(session->progress.get_error_message());
    }
    if (display && display->ready && channel.claim(id, true)) {
      channel.send("RIM1 FRAME %u %u 1\n", id, output->samples);
      output->delivered = true;
    }
    require(output->delivered || !channel.active(id), "no combined pass");
  }
};
}  // namespace rim

int main(int argc, char **argv)
{
  try {
    rim::require(argc == 5 && std::string(argv[1]) == "--serve", "expected --serve BYTES NAME DEVICE");
    rim::Channel channel(std::stoull(argv[2]), argv[3]);
    ccl::log_init([](ccl::LogLevel, const char *, const char *, const char *message) {
      std::fprintf(stderr, "%s\n", message);
    });
    if (const char *level = std::getenv("RIMCYCLES_LOG_LEVEL")) {
      ccl::log_level_set(level);
    }
    ccl::path_init();
    std::thread render([&] {
      try {
        rim::Engine engine(channel, argv[4]);
        rim::Bytes bytes;
        while (channel.next(bytes)) {
          engine.render({bytes});
        }
      }
      catch (const std::exception &error) {
        channel.send("RIM1 ERROR %s\n", error.what());
        std::_Exit(2);
      }
    });
    try {
      channel.read();
    }
    catch (...) {
      channel.shutdown();
      render.join();
      throw;
    }
    channel.shutdown();
    render.join();
    return 0;
  }
  catch (const std::exception &error) {
    std::fprintf(stderr, "rimcycles: %s\n", error.what());
    return 2;
  }
}
