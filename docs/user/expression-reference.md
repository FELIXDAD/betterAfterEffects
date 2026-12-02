# 表达式参考

本文列出 BAE 当前表达式引擎（`crates/bae-anim` 的 QuickJS 前奏 `prelude.js`）提供的函数与对象模型。命名与 After Effects 表达式习惯对齐；实现以仓库代码为准，会随版本扩充。

全局上下文里通常可用 `thisComp`、`thisLayer`、`thisProperty`、`time`、`value`（由求值宿主注入）。

## 库函数

| 函数 |
|---|
| `add()` |
| `sub()` |
| `mul()` |
| `div()` |
| `clamp()` |
| `dot()` |
| `cross()` |
| `length()` |
| `normalize()` |
| `lookAt()` |
| `degreesToRadians()` |
| `radiansToDegrees()` |
| `linear()` |
| `ease()` |
| `easeIn()` |
| `easeOut()` |
| `rgbToHsl()` |
| `hslToRgb()` |
| `hexToRgb()` |
| `seedRandom()` |
| `random()` |
| `gaussRandom()` |
| `noise()` |
| `timeToFrames()` |
| `framesToTime()` |
| `timeToTimecode()` |
| `timeToCurrentFormat()` |
| `timeToNTSCTimecode()` |
| `timeToFeetAndFrames()` |
| `footage()` |
| `comp()` |
| `posterizeTime()` |

`posterizeTime` 由求值宿主在表达式引用它时注入（见 `crates/bae-anim/src/expr/mod.rs`），用于按指定帧率量化 `time`。

## 构造与查找

- `footage`
- `comp`
- `Footage`
- `Comp`
- `Layer`
- `Property`
- `TextStyle`
- `MarkerProperty`
- `MarkerKey`

## `Property`

| 成员 |
|---|
| `value` |
| `valueAtTime` |
| `velocityAtTime` |
| `valueOf` |
| `velocity` |
| `speedAtTime` |
| `speed` |
| `numKeys` |
| `key` |
| `nearestKey` |
| `wiggle` |
| `temporalWiggle` |
| `smooth` |
| `loopOut` |
| `loopIn` |
| `loopOutDuration` |
| `loopInDuration` |
| `propertyIndex` |
| `propertyGroup` |
| `points` |
| `inTangents` |
| `outTangents` |
| `isClosed` |
| `createPath` |
| `getStyleAt` |
| `createStyle` |

## `Layer`

| 种类 | 成员 |
|---|---|
| 属性 | `index` |
| 属性 | `parent` |
| 属性 | `audioActive` |
| 属性 | `source` |
| 属性 | `transform` |
| 属性 | `anchorPoint` |
| 属性 | `position` |
| 属性 | `scale` |
| 属性 | `rotation` |
| 属性 | `zRotation` |
| 属性 | `xRotation` |
| 属性 | `yRotation` |
| 属性 | `orientation` |
| 属性 | `opacity` |
| 属性 | `pointOfInterest` |
| 属性 | `timeRemap` |
| 属性 | `marker` |
| 属性 | `text` |
| 方法 | `sourceRectAtTime` |
| 方法 | `content` |
| 属性 | `rotationX` |
| 属性 | `rotationY` |
| 属性 | `rotationZ` |
| 属性 | `cameraOption` |
| 属性 | `lightOption` |
| 属性 | `materialOption` |
| 属性 | `audioLevels` |
| 方法 | `sampleImage` |
| 方法 | `sourceTime` |
| 方法 | `effect` |
| 方法 | `mask` |
| 方法 | `default` |
| 方法 | `name` |
| 方法 | `maskPath` |
| 方法 | `maskFeather` |
| 方法 | `maskOpacity` |
| 方法 | `maskExpansion` |
| 方法 | `toComp` |
| 方法 | `fromComp` |
| 方法 | `toWorld` |
| 方法 | `fromWorld` |
| 方法 | `toCompVec` |
| 方法 | `fromCompVec` |
| 方法 | `toWorldVec` |
| 方法 | `fromCompToSurface` |
| 方法 | `fromWorldVec` |

## `Comp`

| 成员 |
|---|
| `marker` |
| `name` |
| `width` |
| `height` |
| `duration` |
| `frameDuration` |
| `pixelAspect` |
| `numLayers` |
| `ntscDropFrame` |
| `displayStartTime` |
| `bgColor` |
| `shutterAngle` |
| `shutterPhase` |
| `activeCamera` |
| `layer` |

## 来源

- 前奏：`crates/bae-anim/src/expr/prelude.js`
- 宿主绑定：`crates/bae-anim/src/expr/`

