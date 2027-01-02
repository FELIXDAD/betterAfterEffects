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

在 CMake 配置结束时替换独立目标的入口和输出名，链接选项、后端和安装规则由原项目生成。不改 Cycles 源码。用 `-U CMAKE_PROJECT_INCLUDE` 重新配置即可恢复官方命令行工具。组件文件与主程序隔离，保留 Cycles、Embree、OpenImageIO、OpenImageDenoise、oneTBB 及随附依赖的许可和声明。Windows 的 Embree 还依赖 `sycl9.dll`、`ur_win_proxy_loader.dll` 和 `ur_loader.dll`。不要携带官方示例、Blender 或 NVIDIA SDK 头文件。数据格式见[进程协议](协议.md)。

## 转换本地场景

如需把 Blender 场景转换给组件，用 Blender 5.3 后台执行以下命令。省略输入文件时可转换默认场景。可在 `--out` 后指定 `--scene` 和 `--layer`。使用独立输出目录。脚本只在本次进程内设置依赖图求值所需的参数，不保存源工程。

```powershell
blender --background --factory-startup --disable-autoexec --threads 8 --python-exit-code 1 input.blend --python tools/rimcycles/export_scene.py -- --out converted
```

导出器保留求值后的网格、实例、材质槽、逐角法线、UV、灯光、世界和相机。它从活动输出开始解析着色器连接，并展开节点组。当前支持透视和正交相机以及静态图片。转换器和组件在遇到无法识别的节点或接口时报告错误。成像结果是线性 RGBA，显示变换由调用方执行。
