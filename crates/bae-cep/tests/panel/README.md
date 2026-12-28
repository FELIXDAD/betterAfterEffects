# 扩展面板里的 Node：和 AE 逐项比

一个没有窗口的 CEP 扩展，AE 或 BAE 一启动就跑，把 `checks.js` 里的每一项做一遍（启动程序、读写文件、加密、收发 HTTP、流……），结果写到临时文件夹的 `bae-panel-checks.json`。`expected.json` 是 AE 26.2（CEP 12，Node 17.7.2）在 macOS 上的结果；每一项都写成不看电脑的，所以 Windows 也用同一份。

在 BAE 里跑：`python tools/windows/panel_checks.py <bae> <输出文件夹>`，会自己放好扩展、等结果、逐项比，还写出最慢的几项。后面再写上名字（`http sockets`），就只跑那几项。

加了新的一项，要在 AE 里重新量一次：把这个文件夹复制成 `~/Library/Application Support/Adobe/CEP/extensions/org.bae.checks`（要开着 `PlayerDebugMode`），启动 AE，从临时文件夹取结果，量完把扩展删掉。用 Node 17.7.2 直接跑 `checks.js`，结果和 AE 一样。
