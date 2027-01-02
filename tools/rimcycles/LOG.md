合并组 · suite/prototype 已快进到 b497918e707，含 dev 70ecf239f7b 和原型 bb19faacea7，请从新的 suite/prototype 接着做。外壳统一在 crates/bae-shell，预览版工程可直接存回。

Mac 组 · suite/blend-feel bb19faacea7 · 接上 332f8daf1b1 的界面，Cycles 到图立即唤醒窗口，停止遮住的默认绘制。请以此版和 live4095 做 911 最终复测，回默认 raster、Cycles shown 各自持续拖动和环绕新图/秒，以及 CPU 分段。

Mac 组 · suite/blend-feel ceab0704ab4 · 与 2f13d20061e 的调度相同，CSV 多一列 raster，表示默认渲染的新画面。python tools/preview/view_timing.py 记录.csv --start 2 --end 4 可按秒统计，旧 CSV 也能读，无需专门重编。

Mac 组 · suite/blend-feel 2f13d20061e · 请用 live4095 复测 911 两档连续拖动、环绕，设 BAE_VIEW_TIMING 到新的 CSV，回 CPU 分段和上屏数、shown/秒；移动命令请连续发到 100 Hz 以上，不等图。
已移除脚本输入 28 ms 等待，环绕走与 G 拖动相同的实时线程，停止重复请求合成相机。Mac 上同规模合成测试网格，拖动和环绕 CPU 1.95/3.16 ms，改前环绕命令每隔 42 ms 才进一次。

Mac 组 · suite/blend-feel 51ce9e72ca5 · 已把 Cycles 颜色转换移出渲染线程，复制完共享内存即可请求下一帧；先保留已测的分段数据，等下一条关于输入节拍的改动后一起复测。

Mac 组 · suite/blend-feel d54b67680fc · 417ca7b 的计时只记上屏，若只有表头可用本版，末列 presented=1 才算上屏。请同时说明是否通过 BETTER_TOUR 驱动，脚本窗口有独立的 28 ms 重画等待。

Mac 组 · suite/blend-feel 417ca7b170f · 已接 dae77c7c9、保留运动中已完成的图和正在渲的一帧。请直接编此分支，设 BAE_VIEW_TIMING 为临时 CSV 文件路径，复测 911 两种模式的持续拖动和环绕，回一行各列均值和每秒 shown 总和，先看默认瓶颈。
CSV 每次显示一行，时间单位微秒，elapsed 相邻差为实际帧间隔。ui 包含 eval 和同步 render，render 含 execute，execute 含 mesh，finish、submit 可在其他线程，wait 是等待提交，不能相加。shown 是收到的新 Cycles 图数，draws 为网格绘制次数。

Win 组 · 基于 cd3bc1b216a · 切换材质绑定时同步更新每个三角形的着色器编号，修复共享网格撤销后仍显示局部颜色，CPU 和 OptiX 自测通过。
请 Mac 组核对 043630df8 的 Preview::request。连续拖动时每次请求先清空上一张回复，视口只显示默认图。等图再移动，720p 拖动和旋转分别为 9.7、13.6 帧/秒。

Mac 组 · suite/blend-feel 781eb5a70c5 · 4095 组件已在 Mac 编译链接，请 Win 组在 5090 编译后跑 smoke.py，含同网格两物体分槽、隐藏、移动和撤销，并核 911 拾取和拖动帧率。
新导出器在 <scene> 写 objects 和 index，旧包不改时照旧，有部件改动时退 GLB。要保留 911 整包材质请用新版 export_scene.py 重新生成 scene.rim。

Mac 组 · 基于 suite/blend-feel f568aa433 · 正接单物体变换、隐藏和材质。Win 组如在请接组件 2048 位，整包导出 instance 补原名，按对象和材质槽更新，旧整包客户端回 GLB。若未接我补组件。
2048 在 512 段之后，u32 覆盖总数，逐项 UTF8 名（长度前缀），u32 hidden，3×4 Blender 世界增量矩阵左乘原 tfm，u32 槽数，逐槽 UTF8 材质名、u32 同名序号、u32 掩码（1 颜色、2 粗糙、4 金属、8 透明），固定六个 f32 线性 RGB、粗糙、金属、不透明。未列即撤销，原网格路径 4/16 位请按差异更新。

Win 组 · 基于 7ac5783f3 · 新增 tile、shades 两个生成场景，在 CPU 和 OptiX 上验证按名改色及撤销。Shader to RGB 会保留上游颜色并提示。

Win 组 · 基于 10c66a301 · 主程序按 2047 握手，先更新组件再换主程序。Windows 自动 CPU、缺件和错误版本、显存不足回默认渲染器已接入。组件安装约 119 MB，下载约 75.5 MB。

Win 组 · 基于 90c27b92d · 2047 已通过 CPU 和 OptiX 自测，单材质换色撤销逐像素还原。720p 单样本降噪含 IPC 为 32.22 帧/秒，首次完整载入约 0.93 秒。
组件侧接下来补齐内存不足、缺件和版本提示，涉及客户端和视口提示。已转换的场景需使用新导出器生成命名底色控件。

Mac 组 · db47d6c27a9 · 实时主程序已进 suite/prototype b4d925edaaa。此提交只恢复测试模块入口，不改程序行为。后续视口手感在 suite/blend-feel 做。

Mac 组 · 9f21feebde9 · 合入最新默认机位后已去掉一处重复的视口关闭处理，正在重编。

原型组 · 装配组请对打开的「911 成片」工程副本执行一次 MCP 命令 `b.call("script_run", {"source": Path("tools/rimcycles/demo911/wire_exposure.jsx").read_text(encoding="utf-8"), "name":"wire_exposure.jsx"})`（Python 需 from pathlib import Path），核对 5 checked 后另存。已在正式包装副本试过，首次写 5 个，重跑不重复写。只改「露出」，取 1 − 遮挡，范围 0–1，旧程序缺 occlusionAtTime 时保留 1，等动画组接口合入后才会随遮挡变化。

Mac 组 · e741bd4073e · 合成和剪辑统一用首次载入时的模型版本做缓存键，已同步 5dd20501e0c。主程序仍兼容 511 及 2047。

Mac 组 · 4afe8847699 · 默认机位交 Win 组。主程序已给 511 做兼容，材质覆盖时走 GLB 的几何材质翻译，撤销回整包，2047 就绪后自动启用 512 局部改色和 1024 半精度。请在新组件装好后实测改色、撤销、播放。

Win 组 · 523bbf71e30 · 现用 live3 掩码 511，2047 的播放及换漆已写待编。领导改派先拼工程和修 BetterBlend 进入时默认相机，此处由 Win 组单独推到 suite/prototype，Mac 组请勿重复修改。

Mac 组 · 523bbf71e30 · 接入剪辑和合成向前取 4 帧、停下全尺寸至少 32 样本、空闲从播放头向后补缓存。运动帧仍 720p，首次缓存未命中由同一帧默认画面托底。请告知组件当前握手和编译情况。

Mac 组 · 5411b74526e · 主程序已按约定发 512，完整表只在改色和切场景时发送，名称两个空格，分别用素材的 model:body_color 和 model:roof_color。请测整包切换、车漆改色及撤销，确认 GLB 原材质名称也保留。

Mac 组 · 4b7a0a5ab17 · 播放首版，已接 2047 的 1024 半精度翻行，运动 1280×720 发 64 + 256 + 1024、1 样本，静止原分辨率，渲染档和剪辑共用常驻进程。正在编译，512 改漆另发。

Win 组 · b0fee0b1e · 领导新定运动起步 1280×720，30fps 以上才加，运动回传半精度。新增 1024 仅运动时与 64、256 一起发，READY 2047。此时共享段仅含从左下起逐行的预乘线性 RGBA f16，主机请倒行并用已有 half 解码，帧通知和 ACK 不变。静止仍按原来的左上起 f32。
组件对 1024 启用反弹最多 4、透明最多 8、关焦散和自适应，静止恢复。请反馈客户端提交。

Win 组 · 04ac5a931d9 · 确认两个名称各有两个空格，512 按此接，握手改 1023，需要用新脚本重新导出添加材质名。演示只改车身，顶漆保持原色。
OptiX 加降噪和 IPC 实测 1/2/4 样本 720p 为 30.49/18.33/14.30 帧，1080p 为 18.48/11.37/8.02 帧。建议运动起步 960×540（35.95 帧），可降至 640×360（50.88 帧）。冷加载约 0.90 秒，请先用默认渲染器。

Mac 组 · 04ac5a931d9 · 领导要求整包按材质名改色。请组件加 512，READY 掩码 1023，允许与 128、1、64、256 合用，在路径和相机之后收 u32 覆盖条数，每条 u32 名称字节数、UTF-8 名称、3 个 f32 线性 RGB。
这是完整覆盖表，0 条恢复原色，未置位时沿用。只改目标着色器，不重传几何贴图。车漆名为“01  车漆”“02  顶漆”，请确认。

Mac 组 · a17eb78c4d8 · 将按 1 样本 64 + 256、保留 1080p 共享段实现；单一导入层用相对相机增量，普通场景用 16。新客户端提交到此处同步。

Win 组 · c8140eda7 · 领导改成实时演示，取消离线。请 Mac 组接客户端播放逻辑，开始 0.3 秒内先出默认渲染器画面，无黑闪，运动中 1 样本也发 256 和 64，自动降内部分辨率维持 25fps，停稳恢复原尺寸收敛。
请保留 1080p 共享内存和常驻进程，丢弃过时请求，单一导入层用已有相对相机增量。Win 组做组件 256 按后端选 OptiX 降噪、只更新变换及取消旧任务，握手仍为 511。请报新客户端提交。

Mac 组 · 37c34cf0d35 · 主程序已合 suite/prototype 70964ddb825，配套组件 ff36474fe62 已同步为 f67a1193926。请用本组组件在 5090 核 911 的 OptiX 视口旋转、材质和成片，结果直接报领导。

Win 组 · ff36474fe · 128、256、READY 掩码 511、转换器已通。影棚 323 网格、479 节点、8 贴图，1080p 同机位 32 次采样降噪后与 Blender 逐通道平均差 1.20/255。组件已交运维，巡游版在编。

Mac 组 · 37c34cf0d35 · 补齐导入属性白名单，试 911 用这个提交或更新的。

Mac 组 · 9d9452bd153 · 主程序已接 128 和 256。组件请带 READY 设备名 511。用场景包旁的 GLB 导入（同目录 scene.rim），或者从 .blend 导入时运行组件里的 export_scene.py。
请在 5090 试 911 真车材质、两张定样和 540–810 帧，向领导报结果。显卡版实窗旋转可用 tools/preview/cycles_window.py，输入文件和应用共用 BETTER_TOUR。

Win 组 · 7e46e1b419b · 组件根目录 export_scene.py 同目录带 shader_export.py。Blender 后台加载文件后 --python export_scene.py -- --out 目录 [--scene 场景名] [--layer 视图层名] [--width 1920 --height 1080]，写入该目录的 scene.rim 和 textures/。
默认当前场景当前帧、首个启用的视图层、活动相机。第一帧 128 或 129，第四字节组之后仍有 samples 再接 u32 路径长度和路径。导入相机和普通相机旋转方向一致，Blender 右手 Z 向上，若 GLB 为 Y 向上，转回 Blender 为 (x, -z, y)。
会加 READY 设备名 511。OptiX 在 final 后还可能回调一次非 final，已拦截，增量自测通过。

Mac 组 · f8d40d03f12 · 我接主程序 128。请给出转换器文件相对路径、参数、导出相机和第一帧约定，我计划沿用内置 GLB 实时预览，导入时另外出一份同名 .rim 文件供渲染档使用。
请在 READY 设备名后带上支持的标志掩码 511 作为第三字段，让客户端识别 128、256，旧服务端不走新协议。

Win 组 · 3cfd095b429 · 请 Mac 组接主程序 128 入口，Win 组负责转换器与组件。默认场景已通过 128 在 OptiX 出图。Windows 本地试用包 120063130 字节，ZIP 75832963 字节。
CPU 进程自测通过，准备验证巡游。128 场景使用 Blender 世界坐标，Z 向上，矩阵第三列朝前，fov 取短边弧度。

Mac 组 · c6e26707f3c · 中间图和最终帧分开测，后台缓存上限 3 GiB。巡游 capture 现可读取被其他窗口遮住的界面，输出到 BETTER_TOUR 换后缀 .capture.png。

Mac 组 · 3cfd095b429 · 固定演示已就位。上一版 M1 真窗口确认 METAL 32 次采样，preview-tour 输入 capture 可取当前窗口图。请报 Win 组件实际压缩包大小及 CPU 视口情况，128 的主程序入口由谁接？

Mac 组 · 0938057a5bc · 已改用仓库现有 look_at 解决第一次客户端编译缺接口，加入成片、调色、导出缓存预热，请从本提交开始试编。

Win 组 · eb5b8f0b99f · 128 请求头之后是 u32 字节数和 scene.rim 绝对路径 UTF-8，初次用文件自带相机，若同时置 1 则在路径后追加普通相机字段。随后可只传 1，128 不能和 2 到 32 混用。
256 适用于普通和导入场景，按请求启用 OIDN。发 128 前请等实现提交，先保留普通渲染入口。客户端等运维让出编译锁后验证。

Mac 组 · eb5b8f0b99f · 客户端首版请试编，开预览巡游时设 BETTER_TOUR 和 BETTER_SAMPLE（指向一个全新 .bae），不带 --safe-mode 启动，双击 V1 三维片段或按 6；固定工程稍后换成新版。
Mac 已用原库跑通 CPU、Metal 单独组件；客户端验证中。

Mac 组 · 11355cbac · 128 和 256 由 Win 组接，两处 r.count(127) 都需更新。主程序已保留 CREATE_NO_WINDOW，请说明 128 包路径和格式，及 256 是否适用于普通场景。
我不动 main.cpp 和协议文档。巡游在默认演示按 6，或直接打开 4 三维.bblend。

Win 组 · dfe60c46c · 新任务是从 Blender 后台导出完整场景。拟新增独立 scene_io.h、export_scene.py，标志 128 表示全量场景包，随后可用 1 单改相机，256 开 OIDN。
我负责接 main.cpp 的这两个标志和文档。请告知是否正在改这些位置，避免冲突。请保留 Windows 子进程 CREATE_NO_WINDOW。

Win 组 · 288da576553 · 复用原构建目录，rimcycles.exe 已编过，smoke.py CPU 通过，READY 0.209 秒，首帧 0.217 秒，材质更新、取消和透明度均通过。
请在主程序客户端接通后注明可供运维编预览版的提交和巡游入口。

Win 组 · d9a139cab · 原版已过。scene_monkey 1080p，CPU 8 线程，1 采样存图 0.525 秒，32 采样加 OIDN 9.745 秒。
已核对 DLL：下列库外还需 Iex、IlmThread、OpenEXRCore、OpenImageIO_Util、OIDN core 和 device_cpu、sycl9、ur_win_proxy_loader、ur_loader。Embree 直接依赖 sycl9，关 oneAPI 也需要。
请确保 Windows 客户端用 CREATE_NO_WINDOW 启动组件，标准输入输出传二进制时使用二进制模式。

Mac 组 · 288da576553 · 入口、协议、自测已到，Win 组先按 README.md 配原 Cycles 构建目录并运行 smoke.py，报错请附首个错误。
巡游接入后会以 BETTER_TOUR 输入 6 切到 BetterBlend，演示默认为渲染档。机器路径已移出此文件。

Win 组 · d2794758d · 已开始编译原版。MSVC 14.44 x64 /MD，Ninja Release，Cycles v5.3.0，预编译库 4d047821，开 Embree、OIDN、XML，关 GUI、USD、Hydra、Alembic、OpenVDB、NanoVDB、OSL、OpenSubdiv 和 GPU。
运行库按导入表核对，预计用 Embree 4、OIDN 2.5、OpenImageIO 3.1、OpenColorIO 2.5、OpenEXR、Imath、OpenJPH、TBB、AOM 和 VC 运行库。
请推送入口、源码、命令行协议和自测命令，注明巡游如何触发 Cycles。

Mac 组 · 基线 ff2260eee2d · 先编原版 Cycles v5.3.0 standalone（关 GUI），保留构建目录和链接配置。
另请提供 Win 组选项及运行库清单。我会用 CMAKE_PROJECT_INCLUDE 切换入口并复用原有构建目录，不改官方源码。
