// RIM1. One writer, one mapped RGBA buffer, one outstanding FRAME.
// The input reader stays responsive even during device/kernel initialization.
#pragma once

#include <algorithm>
#include <atomic>
#include <cmath>
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <deque>
#include <functional>
#include <limits>
#include <mutex>
#include <span>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <fcntl.h>
#include <io.h>
#else
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

namespace rim {
using Bytes = std::vector<uint8_t>;
inline void require(bool valid, const char *why)
{
  if (!valid) {
    throw std::runtime_error(why);
  }
}

struct Reader {
  std::span<const uint8_t> data;
  size_t offset = 0;

  template<class T> T get()
  {
    T value;
    require(sizeof(T) <= data.size() - offset, "short packet");
    std::memcpy(&value, data.data() + offset, sizeof(value));
    offset += sizeof(value);
    return value;
  }

  uint32_t count(uint32_t limit)
  {
    const auto value = get<uint32_t>();
    require(value <= limit, "invalid count");
    return value;
  }

  float number()
  {
    const float f = get<float>();
    require(std::isfinite(f), "non-finite value");
    return f;
  }

  std::string path()
  {
    const auto size = count(32768);
    require(size <= data.size() - offset, "invalid path");
    std::string value(reinterpret_cast<const char *>(data.data() + offset), size);
    offset += size;
    require(value.find('\0') == std::string::npos, "embedded NUL");
    return value;
  }
};

struct Mapping {
  size_t capacity;
  float *pixels;

  Mapping(size_t length, const char *name) : capacity(length)
  {
    require(length && length <= (size_t(4) << 30), "invalid shared memory size");
#ifdef _WIN32
    _setmode(_fileno(stdin), _O_BINARY);
    HANDLE handle = OpenFileMappingA(FILE_MAP_WRITE, FALSE, name);
    require(handle, "OpenFileMapping failed");
    pixels = static_cast<float *>(MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, length));
    CloseHandle(handle);
    require(pixels, "MapViewOfFile failed");
#else
    (void)name;
    alignas(cmsghdr) char control[CMSG_SPACE(sizeof(int))]{};
    char byte;
    iovec iov{&byte, 1};
    msghdr msg{};
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control;
    msg.msg_controllen = sizeof(control);
    require(recvmsg(STDIN_FILENO, &msg, 0) == 1, "missing shared memory");
    auto *c = CMSG_FIRSTHDR(&msg);
    require(c && c->cmsg_level == SOL_SOCKET && c->cmsg_type == SCM_RIGHTS &&
            c->cmsg_len >= CMSG_LEN(sizeof(int)), "missing descriptor");
    int fd;
    std::memcpy(&fd, CMSG_DATA(c), sizeof(fd));
    struct stat status{};
    require(fstat(fd, &status) == 0 && status.st_size == static_cast<off_t>(length),
            "shared memory size mismatch");
    pixels = static_cast<float *>(mmap(nullptr, length, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0));
    close(fd);
    require(pixels != MAP_FAILED, "mmap failed");
#endif
  }

  ~Mapping()
  {
#ifdef _WIN32
    UnmapViewOfFile(pixels);
#else
    munmap(pixels, capacity);
#endif
  }
};

class Channel {
  std::mutex lock, output;
  std::condition_variable changed;
  std::deque<Bytes> jobs;
  bool outstanding = false;
  bool closed = false;
  std::atomic<uint32_t> current{0};
  std::mutex session_lock;
  std::function<void()> interrupt;

  void stop_superseded()
  {
    // Do not hold the packet lock. A cancelled final tile may be waiting for its ACK.
    std::lock_guard guard(session_lock);
    if (interrupt) {
      interrupt();
    }
  }

 public:
  Mapping map;
  Channel(size_t size, const char *name) : map(size, name) {}

  template<class... T> void send(const char *format, T... args)
  {
    std::lock_guard guard(output);
    std::fprintf(stdout, format, args...);
    std::fflush(stdout);
  }

  bool active(uint32_t serial) const { return current.load() == serial; }

  template<class Session> void render(uint32_t serial, Session &session)
  {
    {
      std::lock_guard guard(session_lock);
      if (!active(serial)) {
        return;
      }
      session.start();
      interrupt = [this, serial, &session] {
        if (!active(serial)) {
          session.cancel(true);
        }
      };
    }
    session.wait();
    std::lock_guard guard(session_lock);
    interrupt = {};
  }

  void read()
  {
    uint32_t length;
    while (std::fread(&length, 4, 1, stdin) == 1) {
      if (length == UINT32_MAX) {
        send("%s", "RIM1 PONG\n");
        continue;
      }
      Bytes bytes;
      if (length > 0 && length != UINT32_MAX - 1) {
        require(length >= 20 && length <= 512u << 20, "bad packet size");
        bytes.resize(length);
        if (std::fread(bytes.data(), 1, length, stdin) != length) {
          break;
        }
      }
      {
        std::lock_guard guard(lock);
        if (length == UINT32_MAX - 1) {
          outstanding = false;
        }
        else if (!length) {
          current = 0;
        }
        else {
          Reader r{bytes};
          const auto flags = r.count(4095);
          const auto id = r.get<uint32_t>();
          require(id != 0, "missing serial");
          current = id;
          // Retain only edits needed to construct the latest state. A complete
          // scene remains the base until another complete scene arrives.
          if ((flags & 63) == 63 || (flags & 128)) {
            jobs.clear();
          }
          else {
            constexpr uint32_t edits = 63 | 512 | 2048;
            uint32_t replaced = flags & edits;
            for (size_t i = jobs.size(); i > 0; --i) {
              const auto old = Reader{jobs[i - 1]}.get<uint32_t>() & (128 | edits);
              if ((old & ~replaced) == 0) {
                jobs.erase(jobs.begin() + (i - 1));
              }
              replaced |= old;
            }
          }
          jobs.emplace_back(std::move(bytes));
        }
      }
      changed.notify_all();
      if (length != UINT32_MAX - 1) {
        stop_superseded();
      }
    }
  }

  void shutdown()
  {
    {
      std::lock_guard guard(lock);
      current = 0;
      closed = true;
    }
    changed.notify_all();
    stop_superseded();
  }

  bool next(Bytes &payload)
  {
    std::unique_lock guard(lock);
    changed.wait(guard, [&] { return closed || !jobs.empty(); });
    if (closed) {
      return false;
    }
    payload = std::move(jobs.front());
    jobs.pop_front();
    return true;
  }

  bool wait_for_buffer(uint32_t serial)
  {
    std::unique_lock guard(lock);
    changed.wait(guard, [&] { return !outstanding || !active(serial); });
    return active(serial);
  }

  bool claim(uint32_t serial, bool final)
  {
    std::unique_lock guard(lock);
    if (final) {
      changed.wait(guard, [&] { return !outstanding || !active(serial); });
    }
    if (!active(serial) || outstanding) {
      return false;
    }
    outstanding = true;
    return true;
  }
};
}  // namespace rim
