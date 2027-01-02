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

## Windows 可选组件

将压缩包解到程序目录，使 `components/rimcycles/rimcycles.exe` 与 DLL 同目录。Windows 启动前按[运行文件清单](../../crates/bae-render/src/cycles/windows-runtime.txt)检查文件，进程握手检查 RIM1 和 2047。若组件不完整或版本不符，请重新下载，装好后重新选择 Cycles。没有可用的 NVIDIA 设备时，自动使用 CPU 和 Open Image Denoise，预览会较慢。显存不足时显示默认画面，释放显存后可重新选择 Cycles。

运行 `python tools/rimcycles/package_windows.py <安装目录> <许可目录> <新输出目录>`，同时得到组件目录、校验清单和 ZIP。许可目录须含完整依赖声明、版权和许可证文本。下表记录 Windows x64 本机测试包，含 sm_120 和 OptiX 内核。正式发布需自行构建所需架构的内核并完成许可核查。CPU 和 OptiX 均已在隔离的 DLL 搜索路径中验证，Embree 保留 `sycl9.dll` 和 `ur_win_proxy_loader.dll`，未使用 `ur_loader.dll`。

| 内容 | 安装 MB | 压缩 MB |
| --- | ---: | ---: |
| Cycles 主程序 | 5.77 | 2.65 |
| CUDA 和 OptiX 内核 | 6.87 | 6.87 |
| Open Image Denoise | 47.76 | 43.79 |
| Embree、oneTBB 和 SYCL | 30.72 | 10.75 |
| 图像、色彩和编码库 | 26.54 | 10.97 |
| MSVC 运行库 | 0.78 | 0.31 |
| 转换脚本 | 0.03 | 0.01 |
| 许可及版权文本 | 0.55 | 0.15 |
| 合计（含 ZIP 目录，按十进制计算） | 119.01 | 75.50 |

## 转换本地场景

如需把 Blender 场景转换给组件，用 Blender 5.3 后台执行以下命令。省略输入文件时可转换默认场景。可在 `--out` 后指定 `--scene` 和 `--layer`。使用独立输出目录。脚本只在本次进程内设置依赖图求值所需的参数，不保存源工程。

```powershell
blender --background --factory-startup --disable-autoexec --threads 8 --python-exit-code 1 input.blend --python tools/rimcycles/export_scene.py -- --out converted
```

导出器保留求值后的网格、实例、材质槽、逐角法线、UV、灯光、世界和相机。它从活动输出开始解析着色器连接，并展开节点组。当前支持透视和正交相机以及静态图片。成像结果是线性 RGBA，显示变换由调用方执行。

遇到不支持的着色器节点时，导出器优先沿用含义相近、类型相同的上游输入。找不到对应输入时，按输出类型使用材质参数、噪波纹理或常量。导出日志用 `RIM_APPROX` 标明原节点和替代方式，导入时也会显示提示。若场景转换失败，主程序会提示已采用模型的预览材质。

以下命令生成两个独立的材质测试场景。两者都有名为 `Accent` 的底座材质，可用于检查局部换色和撤销。

```powershell
blender --background --factory-startup --disable-autoexec --threads 8 --python-exit-code 1 --python tools/rimcycles/material_scenes.py -- tile tile
blender --background --factory-startup --disable-autoexec --threads 8 --python-exit-code 1 --python tools/rimcycles/material_scenes.py -- shades shades
```

圆角方块使用噪波、渐变、凹凸和涂层，无需替代。棋盘球会输出 `RIM_APPROX ShaderNodeShaderToRGB -> ShaderNodeBsdfDiffuse.Color`，保留上游棋盘颜色，无法复现 EEVEE 在该节点计算的光照。
