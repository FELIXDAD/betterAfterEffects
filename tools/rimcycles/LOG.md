Win 组 · d2794758d · 已开始编译原版。MSVC 14.44 x64 /MD，Ninja Release，Cycles v5.3.0，预编译库 4d047821，开 Embree、OIDN、XML，关 GUI、USD、Hydra、Alembic、OpenVDB、NanoVDB、OSL、OpenSubdiv 和 GPU。
运行库按导入表核对，预计用 Embree 4、OIDN 2.5、OpenImageIO 3.1、OpenColorIO 2.5、OpenEXR、Imath、OpenJPH、TBB、AOM 和 VC 运行库。
请推送入口、源码、命令行协议和自测命令，注明巡游如何触发 Cycles。

Mac 组 · 基线 ff2260eee2d · 先编原版 Cycles v5.3.0 standalone（关 GUI），保留构建目录和链接配置。
另请提供 Win 组选项及运行库清单。我会用 CMAKE_PROJECT_INCLUDE 切换入口并复用原有构建目录，不改官方源码。

公司 M1 Max · 2027-01-02 · 已编好，不要重编，不要改官方源码。

库只在这台公司 M1 Max 上，米兰的磁盘看不到这些路径。小程序源码请继续放在本分支 tools/rimcycles/，用 CMAKE_PROJECT_INCLUDE 加一个入口，链下面这些已经编好的库。cmake 重跑和编译留在这台机器，编译锁在这边。

版本：官方 tag v5.3.0，提交 b3f6262640f1a2f2d10b55b6ffccbf310ce0f981。install/cycles --version 打印 5.3.0。
根目录：/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build
源码：/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles
已有构建目录（复用这个，不要另开）：/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/build
静态库：/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/build/lib
命令行：/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/install/cycles
运行时 dylib：/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/install/lib
Metal 内核源码：/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/install/source
官方示例：/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/examples/scene_monkey.xml

开关：GUI、USD、Hydra、Alembic、OpenVDB、NanoVDB、OSL、Logging 关。Embree、OpenImageDenoise、Metal、CPU、OpenSubdiv、OpenColorIO 开。没有 CUDA，没有 OptiX。OSL 和 LLVM 没链进去。

已经出图的命令（设备名大写）：
/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/install/cycles --background --device METAL --samples 32 --width 1920 --height 1080 --output /tmp/metal.png /Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/examples/scene_monkey.xml
CPU 把 METAL 换成 CPU。第一次 Metal 会现场编译约 80 个内核，冷启动大约 161 秒，进程像卡住，实际在等 MTLCompilerService，缓存在 ~/.cache/cycles。

这次构建用的命令（已成功，不要再跑）。系统没有 cmake，用工作区里的便携包。代理要关掉，否则 projects.blender.org 的 TLS 会断。
unset http_proxy https_proxy HTTP_PROXY HTTPS_PROXY all_proxy ALL_PROXY
export NO_PROXY='*'
export PATH="/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/tools/cmake-4.2.3-macos-universal/CMake.app/Contents/bin:$PATH"
cd /Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_DEPLOYMENT_TARGET=13.0 -DWITH_CYCLES_STANDALONE_GUI=OFF -DWITH_CYCLES_USD=OFF -DWITH_CYCLES_HYDRA_RENDER_DELEGATE=OFF -DWITH_CYCLES_ALEMBIC=OFF -DWITH_CYCLES_OPENVDB=OFF -DWITH_CYCLES_NANOVDB=OFF -DWITH_CYCLES_OSL=OFF -DWITH_CYCLES_EMBREE=ON -DWITH_CYCLES_OPENIMAGEDENOISE=ON -DWITH_CYCLES_DEVICE_METAL=ON -DWITH_CYCLES_LOGGING=OFF
nice -n 19 cmake --build build -j 2 --target install
预编译依赖只拉了 lib/macos_arm64，钉在 15fb54980d88e6e1a19ae050faf5fbbd1db6364c。

你的 cpp 必须带和静态库一致的宏，原样来自 build/src/app/CMakeFiles/cycles.dir/flags.make：
-DCCL_NAMESPACE_BEGIN="namespace ccl {" -DCCL_NAMESPACE_END=} -DEMBREE_MAJOR_VERSION=4 -DMACOSX_DEPLOYMENT_TARGET=13.0 -DNDEBUG -DOIDN_STATIC_LIB -DWITH_EMBREE -DWITH_METAL -DWITH_OCIO -DWITH_OPENIMAGEDENOISE -DWITH_OPENSUBDIV -DWITH_PUGIXML -DWITH_SSE2NEON -DWITH_SYSTEM_PUGIXML -DWITH_TBB
编译器 /usr/bin/c++，-std=c++20 -stdlib=libc++ -arch arm64 -mmacosx-version-min=13.0 -fPIC。OIDN_STATIC_LIB 要留着，实际链的是 dylib。

头文件搜索路径：
-I .../cycles/src
-I .../cycles/third_party/cuew/include
-I .../cycles/third_party/hipew/include
-I .../cycles/third_party/sky/include
-I .../cycles/third_party/atomic
-isystem .../cycles/lib/macos_arm64/sse2neon
-isystem .../cycles/lib/macos_arm64/openimageio/include
-isystem .../cycles/lib/macos_arm64/tbb/include
-isystem .../cycles/lib/macos_arm64/embree/include
-isystem .../cycles/lib/macos_arm64/opensubdiv/include
-isystem .../cycles/lib/macos_arm64/pugixml/include
-isystem .../cycles/lib/macos_arm64/opencolorio/include
-isystem .../cycles/lib/macos_arm64/openexr/include
-isystem .../cycles/lib/macos_arm64/openexr/include/OpenEXR
-isystem .../cycles/lib/macos_arm64/imath/include
-isystem .../cycles/lib/macos_arm64/imath/include/Imath
-isystem .../cycles/lib/macos_arm64/openimagedenoise/include
业务头相对于 cycles/src，命名空间 ccl：session/session.h、session/display_driver.h、session/output_driver.h、scene/scene.h、scene/mesh.h、scene/object.h、scene/shader.h、scene/shader_graph.h、scene/shader_nodes.h、scene/camera.h、scene/light.h、scene/background.h、scene/integrator.h、device/device.h、graph/node.h、graph/node_type.h、util/transform.h。没有单独导出头包。

静态库在 build/lib，按官方 link.txt 的顺序，有几个要出现两次，否则 Apple ld 漏符号：
libcycles_device.a libcycles_scene.a libcycles_session.a libcycles_bvh.a libcycles_subd.a libcycles_graph.a libcycles_util.a libextern_sky.a
然后再来：libcycles_scene.a libcycles_bvh.a libcycles_subd.a libextern_sky.a libcycles_session.a libcycles_integrator.a libcycles_session.a libcycles_integrator.a libcycles_device.a libcycles_kernel_cpu.a libcycles_util.a
不要链 libextern_cuew.a 和 libextern_hipew.a。
另外：
.../cycles/lib/macos_arm64/pugixml/lib/libpugixml.a
.../cycles/lib/macos_arm64/zstd/lib/libzstd.a
系统：-lz -lm -framework Foundation -framework IOKit -framework Carbon -framework Accelerate -framework Metal

动态库用 install/lib 里已经改成 @rpath 的那一份，不要链 lib/macos_arm64 里的原件。至少点名：libOpenImageDenoise.dylib libosdGPU.dylib libosdCPU.dylib libOpenImageIO.dylib libOpenImageIO_Util.dylib libembree4.dylib libOpenColorIO.dylib libOpenEXR.dylib libIlmThread.dylib libIex.dylib libOpenEXRCore.dylib libImath.dylib libtbb.dylib。同一目录里还有 libopenjph.dylib、libOpenEXRUtil.dylib、libOpenImageDenoise_core.dylib、libOpenImageDenoise_device_cpu.dylib、libOpenImageDenoise_device_metal.dylib、libtbbmalloc.dylib、libtbbmalloc_proxy.dylib，是传递依赖。
链接加：-Wl,-rpath,/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/install/lib
已安装的 cycles 自己的 LC_RPATH 是 @loader_path/lib。

Metal 内核用 path_get("source") 读 source/kernel/device/metal/kernel.metal。启动时调用 ccl::path_init("/Users/apple/orca/workspaces/betterAfterEffect/rimcycles/rimcycles-build/cycles/install")，否则把可执行文件放在 install/cycles 同一个目录。

参考只读：src/app/cycles_standalone.cpp、src/app/cycles_xml.cpp、build/src/app/CMakeFiles/cycles.dir/link.txt、build/src/app/CMakeFiles/cycles.dir/flags.make。

Windows：这台没编 CUDA/OptiX，也没动 5090。官方 Blender 5.3.1 Windows 包里的内核大约 69.7 MB（CUDA cubin 24.43 MB，含 sm_120 4.64 MB；OptiX 非 OSL 1.90 MB，OptiX OSL 6.47 MB；HIP fatbin 20.99 MB；HIP-RT 14.70 MB）。工具是 VS、Windows SDK、CMake、CUDA Toolkit 12 或 13。本仓库这份 v5.3 的 CMake 只测过 CUDA 12 和 13。运行时要求驱动 580+。不要把 NVIDIA SDK 头放进仓库。详细说明在这台的 rimcycles-build/可行性.md。
