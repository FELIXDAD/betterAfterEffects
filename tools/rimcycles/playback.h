// Cycles converts the denoised pass to half4 on the device. Map the client
// buffer as the display texture, without staging full-precision render passes.
#pragma once
#include "channel.h"
#include "scene/integrator.h"
#include "session/display_driver.h"

namespace rim {
struct PlaybackDisplay final : ccl::DisplayDriver {
  Channel &channel;
  int width = 0, height = 0;
  bool ready = false;

  explicit PlaybackDisplay(Channel &owner) : channel(owner) {}

  void next_tile_begin() override {}
  void zero() override { ready = false; }
  void draw(const Params &) override {}
  bool update_begin(const Params &, int w, int h) override
  {
    ready = false;
    return w == width && h == height;
  }
  ccl::half4 *map_texture_buffer() override
  {
    return reinterpret_cast<ccl::half4 *>(channel.map.pixels);
  }
  void unmap_texture_buffer() override { ready = true; }
  void update_end() override {}
};

struct Sampling {
  int bounces, transparent;
  bool reflective, refractive, adaptive;

  explicit Sampling(const ccl::Integrator &i)
      : bounces(i.get_max_bounce()),
        transparent(i.get_transparent_max_bounce()),
        reflective(i.get_caustics_reflective()),
        refractive(i.get_caustics_refractive()),
        adaptive(i.get_use_adaptive_sampling())
  {
  }

  void apply(ccl::Integrator &i, bool playing) const
  {
    i.set_max_bounce(playing ? std::min(bounces, 4) : bounces);
    i.set_transparent_max_bounce(playing ? std::min(transparent, 8) : transparent);
    i.set_caustics_reflective(!playing && reflective);
    i.set_caustics_refractive(!playing && refractive);
    i.set_use_adaptive_sampling(!playing && adaptive);
  }
};
}  // namespace rim
