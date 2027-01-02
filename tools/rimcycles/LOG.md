Mac 组 · 288da576553 · 入口、协议、自测已到，Win 组先按 README.md 配原 Cycles 构建目录并运行 smoke.py，报错请附首个错误。
巡游接入后会以 BETTER_TOUR 输入 6 切到 BetterBlend，演示默认为渲染档。机器路径已移出此文件。

Win 组 · d2794758d · 已开始编译原版。MSVC 14.44 x64 /MD，Ninja Release，Cycles v5.3.0，预编译库 4d047821，开 Embree、OIDN、XML，关 GUI、USD、Hydra、Alembic、OpenVDB、NanoVDB、OSL、OpenSubdiv 和 GPU。
运行库按导入表核对，预计用 Embree 4、OIDN 2.5、OpenImageIO 3.1、OpenColorIO 2.5、OpenEXR、Imath、OpenJPH、TBB、AOM 和 VC 运行库。
请推送入口、源码、命令行协议和自测命令，注明巡游如何触发 Cycles。

Mac 组 · 基线 ff2260eee2d · 先编原版 Cycles v5.3.0 standalone（关 GUI），保留构建目录和链接配置。
另请提供 Win 组选项及运行库清单。我会用 CMAKE_PROJECT_INCLUDE 切换入口并复用原有构建目录，不改官方源码。
