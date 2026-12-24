# Windows 基线代码分布

取自 [基线构建](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/51640826880) 的 x64 主程序和配套 PDB。可执行文件共 52,290,048 字节，其中机器码节占 86.31%。其余部分以只读数据为主。表中节长按文件位置计算，文件头另占 1,024 字节。

用 `python tools/tiny/profile_windows.py bae.exe` 读取同目录符号，按地址消除重叠，再按 Rust 名称的第一个命名空间估算库的份额。内联代码记在调用方，无法命名的归入 `?`。函数表按名称合计。泛型表去除具体类型参数，按剩余独立地址数排序。多个实例若被链接器合并，只计一次。三张表是同一段代码的不同分法，不能相加。

|节|文件字节|
|---|---:|
|.text|45132800|
|.rdata|6148608|
|.data|297472|
|.pdata|525824|
|.rsrc|14848|
|.reloc|169472|

.text 内 44939373 字节有函数范围，193427 字节未归属。相同地址只计一次。

|首个命名空间|字节|占 .text|地址数|
|---|---:|---:|---:|
|`core`|5185749|11.49%|—|
|`bae_ui_motion`|3439264|7.62%|—|
|`bae_model`|2416073|5.35%|—|
|`bae`|2099579|4.65%|—|
|`bae_effects`|1911527|4.24%|—|
|`alloc`|1822393|4.04%|—|
|`bae_render`|1676875|3.72%|—|
|`std`|1592949|3.53%|—|
|`loro_internal`|1442784|3.20%|—|
|`?`|1111437|2.46%|—|
|`bae_media`|1078788|2.39%|—|
|`serde_json`|1041010|2.31%|—|
|`serde_core`|1021778|2.26%|—|
|`naga`|1001695|2.22%|—|
|`bae_anim`|957280|2.12%|—|
|`hashbrown`|954875|2.12%|—|

|函数|字节|占 .text|地址数|
|---|---:|---:|---:|
|`bae_ui_motion::viewer::impl$2::ui`|159583|0.35%|—|
|`bae_render::exec::execute`|127088|0.28%|—|
|`bae::ui::workspace::Workspace::frame_ui`|106881|0.24%|—|
|`bae::startup::run`|106333|0.24%|—|
|`bae_ui_motion::actions::act`|102219|0.23%|—|
|`bae_interop_ai::native::read`|100585|0.22%|—|
|`bae::shell::impl$8::about_to_wait`|99589|0.22%|—|
|`bae_effects::registry::closure$0`|98068|0.22%|—|
|`bae::document::Document::write_aep_with<bae_ui_motion::dialogs::ae_import::ae_effect_lookup::closure_env$0>`|82705|0.18%|—|
|`toml::value::impl$19::deserialize_any<bae_plugin::manifest::_::impl$0::deserialize::__Visitor>`|75847|0.17%|—|
|`bae_ui_motion::viewer::select_tool::frame`|64982|0.14%|—|
|`bae_ui_motion::timeline::TimelinePanel::row_ui`|64414|0.14%|—|
|`bae_script::host::answer`|62948|0.14%|—|
|`bae::shell::Shell::redraw`|62910|0.14%|—|
|`bae::document::Document::pump_sync`|62796|0.14%|—|
|`egui::context::ContextImpl::begin_pass`|60128|0.13%|—|

|泛型族（估算）|字节|占 .text|地址数|
|---|---:|---:|---:|
|`core::ptr::drop_glue`|1131115|2.51%|4163|
|`core::ops::function::FnOnce::call_once`|986373|2.19%|2255|
|`core::fmt::impl$80::fmt`|676948|1.50%|1254|
|`alloc::sync::Arc::drop_slow`|188633|0.42%|529|
|`hashbrown::raw::RawTable::reserve_rehash`|698230|1.55%|497|
|`serde_core::de::impl$1::fmt`|11472|0.03%|473|
|`alloc::raw_vec::RawVec::grow_one`|27428|0.06%|334|
|`bae_ui::dialog::with_contents::closure$0`|170339|0.38%|334|
|`serde_core::de::impl$5::deserialize`|703925|1.56%|309|
|`schemars::generate::SchemaGenerator::json_schema_internal`|258630|0.57%|298|
|`core::any::impl$0::type_id`|3374|0.01%|241|
|`alloc::vec::spec_from_iter_nested::impl$1::from_iter`|97698|0.22%|214|
|`alloc::vec::spec_from_iter_nested::impl$0::from_iter`|108399|0.24%|213|
|`core::ops::function::impls::impl$3::call_mut`|66541|0.15%|205|
|`std::sys::backtrace::__rust_begin_short_backtrace`|636322|1.41%|199|
|`std::sync::once_lock::OnceLock::initialize`|16587|0.04%|198|
