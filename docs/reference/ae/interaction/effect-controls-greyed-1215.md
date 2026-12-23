# AE 26.2.1：效果控件里哪些行会变灰（2026-12-15 实测）

AE 的脚本读不到某一行是否变灰，只能看屏幕。方法如下：

1. 给纯色层加一个效果，把效果控件面板最大化，按住 Cmd 点两下效果的展开箭头（先全部收起，再全部展开，各组都会打开）。
2. 用脚本把每个复选框和下拉菜单依次设成每个值。
3. 每个值截一次屏，按每行名称和数值文字的亮度判断有没有变灰。正常的名称亮度约 176，变灰后约 106。
   - 早期的几批只截两屏（顶部一屏，再往下滚一屏），按屏幕位置比较。
   - 从时间扭曲开始，每个值都从一个新加的效果开始，从头到尾逐屏截图（每屏滚 45 行，约 675 像素，相邻两屏有重叠）。再用 macOS 的文字识别读出每一行的名字，按名字而不是按位置比较，所以变灰的行收起箭头、后面的行上移也不会错位。

参数编号用 AE 的参数号：参数 match name 末尾的数字，如 `ADBE Exposure2-0007` 的 7，也就是 BAE 里 `EffectParamDef.id`。下拉菜单的项名取自 AE 自带的字符串（`$$$/AE/<效果>/LStr/…` 或插件里的菜单串），菜单里的分隔线（`(-`）也占一个编号。

注意：有的效果只在效果控件重新向效果要界面时才刷新变灰状态（例如变换的统一缩放）。脚本改值后，要先取消选中图层再选中，屏幕才会更新。下面的结果都是这样核对过的。

## 已确认的规则

### 色相/饱和度 `ADBE HUE SATURATION`（K 已在 #1022 实现）
- 彩色化（7）关：彩色化色相 8、彩色化饱和度 9、彩色化亮度 10 变灰。
- 彩色化开：通道控制 2、主色相 4、主饱和度 5、主亮度 6 变灰；通道范围 3 不变灰。

### 曝光度 `ADBE Exposure2`（K 已在 #1022 实现）
- 通道（1）= 主要通道：红、绿、蓝三组（7–21，组名和组内各行）变灰。
- 通道 = 单个通道：主要组（2–6）变灰。

### 变换 `ADBE Geometry2`
- 统一缩放（11）开（默认）：第二个缩放行（4，缩放宽度）变灰，而且这一行没有名字；第一行（3）叫“缩放”。
- 统一缩放关：两行分别叫“缩放高度”（3）和“缩放宽度”（4），都可用。
- “使用合成的快门角度”（9）开时，快门角度（10）**不**变灰。

### 分形杂色 `ADBE Fractal Noise`
- 统一缩放（9）开（默认）：缩放宽度 11、缩放高度 12 变灰（名字照常显示）。
- 统一缩放关：缩放 10 变灰，缩放宽度、缩放高度可用。
- 循环演化（25）关（默认）：循环（旋转次数）26 变灰；开时可用。

### 湍流置换 `ADBE Turbulent Displace`
- 循环演化（8）关（默认）：循环（旋转次数）9 变灰；开时可用。
- 固定（12）= 全部固定（3，默认）或锁定全部固定（11）：调整图层大小（13）变灰；其他固定方式下可用。
  固定菜单：1 无、2 分隔线、3 全部固定、4 水平固定、5 垂直固定、6 左侧固定、7 右侧固定、8 顶部固定、9 底部固定、10 分隔线、11 锁定全部固定、12–17 锁定水平/垂直/左侧/右侧/顶部/底部固定。

### CC Toner `CC Toner`
色调（5）菜单：1 Duotone、2 Tritone（默认）、3 Pentone、4 分隔线、5 Solid。
- Duotone：Brights 6、Midtones 2、Darktones 7 变灰。
- Tritone：Brights 6、Darktones 7 变灰。
- Pentone：没有变灰的行。
- Solid：Highlights 1、Brights 6、Darktones 7、Shadows 3 变灰（只剩 Midtones）。

### 填充 `ADBE Fill`
- 没有用到蒙版时（填充蒙版 1 = 无，所有蒙版 7 关；测试图层上没有蒙版）：水平羽化 3、垂直羽化 4 变灰。
- 所有蒙版开：填充蒙版 1 变灰，两个羽化可用。
- 推断（图层没有蒙版，没法测）：填充蒙版选了某个蒙版时，羽化也可用。

### 描边 `ADBE Stroke`
- 所有蒙版（10）关：按顺序描边（11）变灰。
- 所有蒙版开：路径 1 变灰，按顺序描边可用。

### CC Glass `CC Glass`
使用（23）：1 Effect Light（默认）、2 AE Lights。灯光类型（11）：1 Distant Light（默认）、2 Point Light。
- Effect Light + Distant Light：灯光位置 13 变灰。
- Point Light：灯光方向 14 变灰，灯光位置可用。
- AE Lights：灯光强度 9、灯光颜色 10、灯光类型 11、灯光高度 12、灯光位置 13、灯光方向 14 全部变灰。

### CC Drizzle `CC Drizzle`、CC Mr. Mercury `CC Mr. Mercury`
灯光组和 CC Glass 完全一样（Using：Effect Light / AE Lights；Light Type：Distant Light / Point Light）：
- CC Drizzle：Using 22，灯光各行 Light Intensity 8、Light Color 9、Light Type 10、Light Height 11、Light Position 12、Light Direction 13。Distant 时 12 变灰，Point 时 13 变灰，AE Lights 时 8–13 全部变灰。
- CC Mr. Mercury：Using 31，灯光各行 17–22（顺序同上）。Animation、Influence Map 不影响变灰。

### CC Force Motion Blur `CC Force Motion Blur`
- Override Shutter Settings（2）关：Shutter Angle 3、Shutter Phase 5 变灰（默认开）。Native Motion Blur 不影响变灰。

### CC Page Turn `CC Page Turn`
控制（8）：1 Classic UI、2 分隔线、3 Top Left Corner、4 Top Right Corner、5 Bottom Left Corner、6 Bottom Right Corner（默认）。
- 四个角的模式：折叠方向 2 变灰。
- Classic UI：折叠方向可用。
- 渲染（7）不影响变灰。

### CC Light Rays `CC Light Rays`
- 形状（5）= Round（1，默认）：方向 6 变灰；Square（2）时可用。
- 来源颜色（7）开（默认）：颜色 8 变灰。
- 来源颜色关：颜色可用，允许增亮（10）变灰。

### CC Sphere `CC Sphere`
- 渲染（8）= Outside（2）：内部阴影 23 变灰（这一行在屏幕最下面，只露出一半；下面的透明度衰减 24 没看到）。Full（1，默认）和 Inside（3）都不变灰。

### 时间扭曲 `ADBE Timewarp`
方法（1）：1 全帧、2 帧混合、3 像素运动（默认）。调整时间方式（2）：1 速度（默认）、2 源帧。快门控制（25）：1 手动、2 自动（默认）。
- 方法 = 全帧或帧混合：“调节”组里的各行变灰：矢量详细信息 6、全局平滑度 8、局部平滑度 9、平滑迭代 10、从一个图像开始构建 12、适当明亮度更改 13、过滤 14、错误阈值 15、块大小 16、红色权重 18、绿色权重 19、蓝色权重 20（组名“调节”“平滑”“权重”不变灰）。遮罩图层、遮罩通道、变形图层、显示不变灰。
- 调整时间方式 = 速度：源帧 4 变灰；= 源帧：速度 3 变灰，源帧可用。
- 启用运动模糊（24）关（默认）：快门控制 25、快门角度 26、快门采样 27 变灰。
- 启用运动模糊开：快门控制、快门采样可用；快门角度只在快门控制 = 手动时可用，= 自动时仍变灰。

### 阴影/高光 `ADBE ShadowHighlight`
- 自动数量（1）开（默认）：阴影数量 2、高光数量 3 变灰。
- 自动数量关：瞬时平滑（秒）4 变灰，阴影数量、高光数量可用。
- 场景检测 5 只在自动数量开、而且瞬时平滑大于 0 时可用；瞬时平滑为 0（默认）或自动数量关时变灰。打开场景检测不改变其他行。

### 照片滤镜 `ADBE PhotoFilterPS` 和 `ADBE Photo Filter`
滤镜（1）菜单：1–18 暖色滤镜 (85)、暖色滤镜 (81)、冷色滤镜 (80)、冷色滤镜 (82)、红、橘红、黄、绿、青、蓝、紫、品红、棕褐、深红、深蓝、翡翠绿、深黄、水下，19 分隔线，20 自定义。
- 除“自定义”外的所有滤镜：颜色 2 变灰，色块显示所选滤镜的颜色。
- 自定义：颜色可用。（脚本把值设成分隔线 19 时，界面也按“自定义”处理。）
- `ADBE PhotoFilterPS` 的菜单多了暖色滤镜 (LBA)、冷色滤镜 (LBB)，共 22 项：21 分隔线，22 自定义。规则相同：自定义（以及分隔线 21）时颜色可用，其他滤镜时颜色变灰。

### 网格 `ADBE Grid`
大小依据（2）：1 边角点（默认）、2 宽度滑块、3 宽度和高度滑块。
- 边角点：宽度 4、高度 5 变灰。
- 宽度滑块：边角 3、高度 5 变灰。
- 宽度和高度滑块：边角 3 变灰。
- 反转网格、混合模式不影响变灰。

### 棋盘 `ADBE Checkerboard`
大小依据（2）：1 边角点、2 宽度滑块（默认）、3 宽度和高度滑块。规则和网格一样：
- 边角点：宽度 4、高度 5 变灰。
- 宽度滑块：边角 3、高度 5 变灰。
- 宽度和高度滑块：边角 3 变灰。

### 径向阴影 `ADBE Radial Shadow`
- 渲染（6）= 常规（1，默认）：颜色影响 7 变灰；= 玻璃边缘（2）：可用。
- 仅阴影、调整图层大小不影响变灰。

### 粗糙边缘 `ADBE Roughen Edges`
边缘类型（1）：1 粗糙化（默认）、2 颜色粗糙化、3 剪切、4 刺状、5 生锈、6 生锈颜色、7 影印、8 影印颜色。
- 边缘颜色 10 只在颜色粗糙化、生锈颜色、影印颜色时可用，其他类型时变灰。
- 循环演化（12）关（默认）：循环（旋转次数）13 变灰；开时可用（同分形杂色）。

### 像素运动模糊 `ADBE OFMotionBlur`
快门控制（1）：1 手动（默认）、2 接受图层切换及合成设置。
- 接受图层切换及合成设置：快门角度 2、快门采样 3 变灰；手动时都可用。

### 高级溢出抑制器 `ADBE Spill2`
方法（1）：1 标准（默认）、2 极致。
- 标准：“极致设置”组名 2 和其中的抠像颜色 3、容差 4、降低饱和度 5、溢出范围 6、溢出颜色校正 7、亮度校正 8 变灰；极致时都可用。

### 调整柔和遮罩 `ADBE RefineMatte2`
- 计算边缘细节（24）关：其他边缘半径 25、查看边缘区域 26 变灰。
- 查看边缘区域（26）开：平滑 27、羽化 36、对比度 30、移动边缘 33、Chatter Reduction 35 变灰。
- Chatter Reduction（35）= 1（关，默认）：减少震颤 29 变灰；其他值时可用。
- 更多运动模糊（8）关（默认）：“运动模糊”组名 17、每帧样本 9、快门角度 10、较高品质 14 变灰。
- 净化边缘颜色（11）关：“净化”组名 19、数量 22、扩展平滑的地方 12、增大半径 2、查看地图 20 变灰。

### 调整实边遮罩 `ADBE RefineRBMatte`
- 使用运动模糊（8）关：“运动模糊”组名 17、每帧样本 9、快门角度 10、较高品质 14 变灰（默认开，都可用）。
- 净化边缘颜色（11）关：“净化”组名 19、数量 22、扩展平滑的地方 12、增大半径 2、查看地图 20 变灰。

### 卡片擦除 `APC CardWipeCam`
摄像机系统（28）：1 摄像机位置（默认）、2 边角定位、3 合成摄像机。灯光类型（64）：1 点光源、2 远光源（默认）、3 首选合成灯光。行数和列数（8）：1 独立（默认）、2 列数受行数控制。
- 摄像机位置：“边角定位”组名 100 和左上角 44、右上角 46、左下角 48、右下角 50、自动焦距 52、焦距 54 变灰。
- 边角定位：“摄像机位置”组名 98 和 X/Y/Z 轴旋转 30/32/34、X、Y 位置 36、Z 位置 38、焦距 40、变换顺序 42 变灰；边角定位组（含焦距 54）可用。自动焦距（52，默认关）打开后焦距是否变灰没测。
- 合成摄像机：摄像机位置组和边角定位组都变灰。
- 灯光类型 = 首选合成灯光：灯光强度 56、灯光颜色 58、灯光位置 60、灯光深度 62 变灰（周围光 66 不变灰）；点光源、远光源都不变灰。
- 列数受行数控制：列数 12 变灰。
- 翻转轴、翻转方向、翻转顺序、变换顺序不影响变灰。

### Lumetri 颜色 `ADBE Lumetri`
每个部分都有自己的“现用”复选框，关掉后这一部分的行变灰（复选框本身不变灰）：
- 基本校正的现用（3）关：输入 LUT 5、“颜色”组名 6、白平衡 94、色温 7、色调 8、饱和度 20、“灯光”组名 10、曝光度 11、对比度 12、高光 13、阴影 14、白色 15、黑色 16，以及“重置”17、“自动”18 两个按钮变灰。
- 创意的现用（23）关：Look 25、强度 26、“调整”组名 27、淡化胶片 28、锐化 29、自然饱和度 30、饱和度 31、分离色调 32、色调平衡 33 变灰。
- 曲线的现用（37）关：RGB 曲线 39 和色相饱和度曲线里的五对选择器与曲线（113/42、114/106、115/108、116/110、117/112）变灰；各小节自己的现用复选框（118、104、105、107、109、111）不变灰。
- RGB 曲线的现用（118）关：RGB 曲线 39 变灰。色相与饱和度（104）、色相与色相（105）、色相与亮度（107）、亮度与饱和度（109）、饱和度与饱和度（111）的现用关：各自的选择器和曲线变灰。
- 色轮的现用（46）关：色轮 47 变灰。
- HSL 次要的现用（68）关：设置颜色 70、添加颜色 71、移除颜色 72、“HSL 滑块”73、显示蒙版 74、蒙版颜色菜单 75、反转蒙版 76、“优化”组名 80、降噪 81、模糊 82、“更正”组名 84、色温 86、色调 87、对比度 88、锐化 89 和 HSL 次要的“重置”按钮 77 变灰（饱和度 90 在这一次的截图里没读到）。
- 晕影的现用（50）关：数量 51、中点 52、圆度 53、羽化 54 变灰。
- 高动态范围（62）开：输入 LUT 5 和基本校正的“自动”按钮 18 变灰（“重置”17 不变灰），整个“创意”部分（组名 22、它的现用 23 和其中各行）变灰；同时会多出几行 HDR 专用的行（HDR 白色、HDR 高光、HDR 范围），这是显示/隐藏，不是变灰。
- 人脸检测、显示蒙版、反转蒙版、Legacy Tone And Saturation、Auto Color 不影响变灰。色彩空间（130）用脚本改不了值，没测到。

### CC Particle World `CC Particle World`
CC 效果在中文版 AE 里也是英文名字。菜单（括号里是编号，分隔线也占号）：
- Animation（15）：Explosive 1（默认）、Direction Axis 2、Cone Axis 3、Viscouse 5、Twirl 6、Twirly 7、Vortex 8、Fire 9、Jet Sideways 11、Fractal Omni 13、Fractal Uni 14。
- Particle Type（23）：Line 1（默认）、Star 2、Shaded Sphere 4、Faded Sphere 5、Darken&Faded Sphere 6、Bubble 7、Motion Polygon 9、Motion Square 10、TriPolygon 11、QuadPolygon 12、Textured TriPolygon 13、Textured QuadPolygon 14、Tetrahedron 15、Cube 16、Lens Convex 18、Lens Concave 19、Lens Fade 20、Lens Darken Fade 21、Lens Bubble 22、Textured Square 24、Textured Disc 25、Textured Faded Disc 26。
- Grid Position（56）：Floor 1（默认）、Producer 2、World 3。Floor Action（66）：None 1（默认）、Ice 2、Glue 3、Bounce 4。
- Color Map（28）：Custom 1、Birth to Death 2（默认）、Origin to Death 3、Birth to Origin 4、Origin Constant 5。
- Transfer Mode（39）：Composite 1（默认）、Screen 2、Add 3、Black Matte 4。Depth Cue 的 Type（82）：None 1（默认）、Fade 2、Fog 3。

规则：
- Motion Path（53）关：Motion Path Frames 54 变灰。
- Grid（55）关：Grid Position 56、Grid Subdivisions 58、Grid Size 59 变灰。
- Grid Position = Floor：Grid Axis 57 变灰；Producer、World 时可用。
- Animation：Direction Axis 组的 Axis X/Y/Z（95–97）只在 Direction Axis、Cone Axis、Twirl、Twirly、Vortex、Fractal Uni 时可用；Explosive、Viscouse、Fire、Jet Sideways、Fractal Omni 时变灰（组名不变灰）。另外 Direction Axis、Vortex、Fractal Uni 会让 Volume Shade (approx.) 40 变灰（截图核对过，另一次重新打开 AE 再测结果相同）。
- Floor Action = None：Bounciness 67、Random Bounciness 68、Bounce Spread 69 变灰。Ice：同 None。Glue：这三行仍变灰，而且 Physics 组的 Resistance 41 也变灰。Bounce：三行可用，Resistance 变灰。
- Particle Type（Line 时 Texture Layer 45、Scatter 46、Texture Time 47、Align To Direction 49、Rotation Speed 43、Initial Rotation 42、Rotation Axis 71、Birth Size 24、Death Size 25、Size Variation 26 全部变灰）：
  - 除 Line 外的所有类型：Birth Size、Death Size、Size Variation 可用。
  - TriPolygon、QuadPolygon、Tetrahedron、Cube、Textured TriPolygon、Textured QuadPolygon：Rotation Speed、Initial Rotation、Rotation Axis 也可用。
  - Textured TriPolygon、Textured QuadPolygon、Textured Square、Textured Disc、Textured Faded Disc：Texture Layer、Scatter、Texture Time 可用。
  - Textured Disc、Textured Faded Disc：Align To Direction、Rotation Speed、Initial Rotation 可用，Rotation Axis 仍变灰。Textured Square 的旋转三行和 Align To Direction 都变灰。
  - Textured TriPolygon、Textured QuadPolygon 和五种 Lens：Birth Color 29、Death Color 30、Volume Shade 40 变灰。
- Color Map：Custom 时 Birth Color 29、Death Color 30 变灰，Custom Color Map 组的五个颜色（74–78）可用；其他值时这五个颜色变灰。Origin to Death：Birth Color 变灰；Birth to Origin：Death Color 变灰；Origin Constant：两个都变灰。
- Transfer Mode = Black Matte：Birth Color、Death Color、Volume Shade 变灰。
- Depth Cue Type = None：Distance 83、Fog Color 84 变灰；Fade：Distance 可用，Fog Color 变灰；Fog：两个都可用。
- Position、Radius、Grid Axis、Horizon、Axis Box、Particle Visibility、Render Animation、Texture Time、Align To Direction、Rotation Axis、Composite With Original 的取值不影响其他行。

### CC Particle Systems II `CC Particle Systems II`
Particle Type（18）：Line 1（默认）、Star 2、Shaded Sphere 4、Faded Sphere 5、Shaded&Faded Sphere 6、Bubble 7、Motion Polygon 9、TriPolygon 10、QuadPolygon 11、Cube 12、TetraHedron 13、Textured TriPolygon 14、Textured QuadPolygon 15、Lens Convex 17、Lens Concave 18、Lens Fade 19、Lens Darken Fade 20、Lens Bubble 21。Color Map（24）：Birth to Death 1（默认）、Origin to Death 2、Birth to Origin 3、Origin Constant 4。Transfer Mode（28）：Composite 1、Screen 2、Add 3、Black Matte 4。
- Line：Birth Size 19、Death Size 20、Size Variation 21 变灰；其他类型都可用。
- Textured TriPolygon、Textured QuadPolygon 和五种 Lens：Birth Color 25、Death Color 26 变灰。
- Color Map：Origin to Death 时 Birth Color 变灰，Birth to Origin 时 Death Color 变灰，Origin Constant 时两个都变灰。
- Transfer Mode = Black Matte：Birth Color、Death Color 变灰。
- Animation、Opacity Map、Source Alpha Inheritance 不影响变灰。

### CC Rainfall `CSRainfall`、CC Snowfall `CSSnowfall`
- Composite With Original（Rainfall 16、Snowfall 26）关：Embed Depth %（Rainfall 21、Snowfall 30）变灰。
- Rainfall 的 Transfer Mode、Appearance，Snowfall 的 Stochastic Wiggle、Transfer Mode 不影响变灰。

### 碎片 `APC Shatter`、卡片动画 `APC CardDanceCam`
摄像机系统和灯光的规则和卡片擦除完全一样（菜单项相同）：
- 碎片：摄像机系统 72 = 摄像机位置（默认）时“边角定位”组 148 和左上角 88、右上角 90、左下角 92、右下角 94、自动焦距 96、焦距 98 变灰；= 边角定位时“摄像机位置”组 146 和 X/Y/Z 轴旋转 74/76/78、X、Y 位置 80、Z 位置 82、焦距 84、变换顺序 86 变灰；= 合成摄像机时两组都变灰。灯光类型 108 = 首选合成灯光时灯光强度 100、灯光颜色 102、灯光位置 104、灯光深度 106 变灰。
- 卡片动画：摄像机系统 66，摄像机位置组 112（68/70/72/74/76/78/80），边角定位组 114（82/84/86/88/90/92）；灯光类型 102 = 首选合成灯光时 94/96/98/100 变灰。行数和列数（2）= 列数受行数控制时列数 6 变灰。
- 碎片的视图、渲染、图案（22 种，包括自定义）、白色拼贴已修复、方向、反转渐变、倾覆轴、正面/侧面/背面模式都不影响变灰（自定义碎片图在任何图案下都不变灰）。

### 无线电波 `APC Radio Waves`
波浪类型（2）：1 多边形（默认）、2 图像等高线、3 蒙版。
- 多边形：“图像等高线”组 70 和其中的源图层 18、源中心 20、值通道 22、反转输入 24、值阈值 26、预模糊 28、容差 30、等高线 32 变灰；“蒙版”组 72 和蒙版 66 变灰。
- 图像等高线：“多边形”组 68 和其中的边 8、曲线大小 10、曲线弯曲度 12、星形 14、星深度 16 变灰；蒙版组变灰。
- 蒙版：多边形组和图像等高线组都变灰。
- 星形（14）关（默认）：星深度 16 变灰。
- 参数设置为、值通道、反转输入、反射、配置文件不影响变灰。

### 时间码 `ADBE Timecode`
时间源（9）：1 图层源（默认）、2 合成、3 自定义。
- 时间源不是自定义时：“自定义”组 13 和其中的时间单位 3、丢帧 8、开始帧 4 变灰。
- 显示方框（10）关：方框颜色 11 变灰。
- 显示格式、在原始图像上合成不影响变灰。

### 勾画 `APC Vegas`
描边（52）：1 图像等高线（默认）、2 蒙版/路径。
- 图像等高线：“蒙版/路径”组 56 和路径 50 变灰。
- 蒙版/路径：“图像等高线”组 54 和其中的输入图层 2、反转输入 4、如果图层大小不同 6、通道 10、阈值 12、预模糊 14、容差 16、渲染 44、选定等高线 46、设置较短的等高线 48 变灰。
- 渲染（所有等高线/选定等高线）、通道、片段分布、随机相位、混合模式不影响变灰（渲染选“所有等高线”时选定等高线也不变灰）。

## 通用现象

- 变灰的行如果有展开箭头（滑块、角度盘），效果控件重新建立时会把它收起来，箭头显示为收起（`>`）。
- 变灰的行名字照常显示（变换的“缩放宽度”在统一缩放开时例外：名字留空）。

## 没有变灰的行

每个复选框和下拉菜单的每个值都试过：发光（含发光颜色）、色阶（换通道只重画直方图）、曲线（换通道只重画曲线）、快速方框模糊、高斯模糊、投影、色调、三色调、色彩平衡、阈值、梯度渐变、4 色渐变、相机镜头模糊、径向擦除、线性擦除、百叶窗、定向模糊、亮度和对比度、自然饱和度、黑白、设置遮罩、置换图、波形变形、残影、动态拼贴、镜像、极坐标、镜头光晕、CC Light Sweep、CC Radial Blur、CC Vignette、CC Bend It、CC Radial Fast Blur、CC Vector Blur、简单阻塞工具、频闪灯、书写、卡通（渲染选“填充”或“边缘”也不变灰）、CC Ball Action、CC Bubbles、CC Composite、CC Flo Motion、CC Griddler、CC Hair、CC Kaleida、CC Pixel Polly、CC Wide Time。CC Lens、CC Star Burst、CC Tiler 没有开关或菜单。

## 还没测

音频频谱/波形、添加/移除颜色颗粒、线性颜色键（默认状态没有变灰的行，开关没测完）、粒子运动场（只有图层映射类菜单，暂缓），以及 CC Blobbylize、CC Burn Film、CC Color Offset、CC Cylinder、CC Environment、CC Glue Gun、CC Kernel、CC Light Burst 2.5、CC Mr. Smoothie、CC Plastic、CC RepeTile、CC Smear、CC Split 2、CC Threshold RGB、CC Twister、CC WarpoMatic。
