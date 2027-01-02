# 可选 Cycles 组件

使用 Cycles 官方 v5.3.0 独立仓库（b3f6262640f1a2f2d10b55b6ffccbf310ce0f981）和该提交指定的预编译依赖。按 [官方构建说明](https://github.com/blender/cycles/blob/v5.3.0/BUILDING.md) 获取依赖。无需 Blender 或 Python 运行时。以下命令从本仓库根目录执行，`CYCLES` 指向官方源码，`BUILD` 指向其独立构建目录。已有原版 standalone 构建时沿用原生成器和选项。

```powershell
$entry = (Resolve-Path tools/rimcycles/entry.cmake).Path.Replace('\','/')
cmake -S "$env:CYCLES" -B "$env:BUILD" "-DCMAKE_PROJECT_INCLUDE=$entry" -DWITH_CYCLES_STANDALONE_GUI=OFF
cmake --build "$env:BUILD" --config Release --target install --parallel 6
python tools/rimcycles/smoke.py "$env:CYCLES/install/rimcycles.exe" CPU
```

新建 CPU 构建目录时建议再设以下选项。Metal 保留默认开关，Windows 上的 GPU 构建按需开启 CUDA 和 OptiX 及预编译内核。

```
-DWITH_CYCLES_OSL=OFF -DWITH_CYCLES_USD=OFF -DWITH_CYCLES_HYDRA_RENDER_DELEGATE=OFF
-DWITH_CYCLES_ALEMBIC=OFF -DWITH_CYCLES_OPENVDB=OFF -DWITH_CYCLES_NANOVDB=OFF
-DWITH_CYCLES_DEVICE_CUDA=OFF -DWITH_CYCLES_DEVICE_OPTIX=OFF -DWITH_CYCLES_DEVICE_HIP=OFF
-DWITH_CYCLES_EMBREE=ON -DWITH_CYCLES_OPENIMAGEDENOISE=ON -DWITH_CYCLES_OPENSUBDIV=OFF
```

在 CMake 配置结束时替换独立目标的入口和输出名，链接选项、后端和安装规则由原项目生成。不改 Cycles 源码。用 `-U CMAKE_PROJECT_INCLUDE` 重新配置即可恢复官方命令行工具。组件文件与主程序隔离，保留 Cycles、Embree、OpenImageIO、OpenImageDenoise、oneTBB 及随附依赖的许可和声明。不要携带官方示例、Blender 或 NVIDIA SDK 头文件。数据格式见[进程协议](协议.md)。
