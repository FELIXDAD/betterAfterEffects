# 基线谁占了多少：Mac（arm64）

基线提交上自己编的程序，符号没去掉，`tools/tiny/symdump`、`cost`、`sizemap.py` 列出。
“packed” 是这些代码被最强的一类压缩（上下文混合）压完以后占的字节，重复的代码再大也压得很小，所以按它排。

Code: 37,373,536 bytes in 49,824 functions, 11,061,241 packed.

## By crate that defines the function

| | packed | % of all | bytes | functions |
|---|---:|---:|---:|---:|
| `bae_ui_motion` | 1,011,924 | 9.1 | 3,111,148 | 2,862 |
| `core` | 871,787 | 7.9 | 3,750,096 | 8,751 |
| `bae` | 549,449 | 5.0 | 1,558,536 | 626 |
| `bae_model` | 543,416 | 4.9 | 1,937,196 | 1,561 |
| `bae_effects` | 516,469 | 4.7 | 1,639,272 | 1,251 |
| `bae_render` | 480,235 | 4.3 | 1,235,336 | 740 |
| `C and system` | 387,462 | 3.5 | 1,174,288 | 2,633 |
| `loro_internal` | 384,505 | 3.5 | 1,124,912 | 743 |
| `alloc` | 360,338 | 3.3 | 1,672,808 | 5,200 |
| `std` | 351,656 | 3.2 | 1,516,452 | 2,462 |
| `bae_media` | 281,263 | 2.5 | 764,564 | 595 |
| `bae_anim` | 267,408 | 2.4 | 746,484 | 521 |
| `naga` | 266,696 | 2.4 | 1,029,200 | 1,065 |
| `bae_ui` | 259,583 | 2.3 | 877,488 | 1,598 |
| `bae_interop_ae` | 241,715 | 2.2 | 658,160 | 541 |
| `serde_json` | 232,619 | 2.1 | 1,080,556 | 1,639 |
| `egui` | 223,464 | 2.0 | 694,912 | 869 |
| `bae_interop_ai` | 176,413 | 1.6 | 463,632 | 282 |
| `bae_motion` | 167,170 | 1.5 | 686,828 | 1,189 |
| `wgpu_core` | 159,657 | 1.4 | 607,044 | 709 |
| `bae_sync` | 148,982 | 1.3 | 435,696 | 457 |
| `harfrust` | 132,149 | 1.2 | 364,344 | 288 |
| `read_fonts` | 119,479 | 1.1 | 318,880 | 419 |
| `bae_text` | 105,668 | 1.0 | 258,672 | 142 |
| `bae_extendscript` | 104,222 | 0.9 | 351,652 | 518 |
| `hashbrown` | 100,716 | 0.9 | 888,928 | 1,186 |
| `skrifa` | 100,131 | 0.9 | 238,584 | 154 |
| `bae_aex` | 96,671 | 0.9 | 250,628 | 174 |
| `zune_jpeg` | 94,585 | 0.9 | 393,396 | 184 |
| `bae_plugin` | 88,600 | 0.8 | 256,372 | 237 |
| `bae_script` | 85,623 | 0.8 | 310,692 | 222 |
| `exr` | 79,412 | 0.7 | 241,512 | 106 |
| `zip` | 76,251 | 0.7 | 212,692 | 141 |
| `bae_aex_host` | 62,244 | 0.6 | 218,564 | 156 |
| `generic_btree` | 59,322 | 0.5 | 207,852 | 180 |
| `bae_vector` | 59,041 | 0.5 | 161,884 | 119 |
| `bae_agent` | 58,117 | 0.5 | 192,528 | 196 |
| `wgpu` | 56,811 | 0.5 | 159,816 | 139 |
| `epaint` | 54,873 | 0.5 | 134,560 | 73 |
| `bae_package` | 54,845 | 0.5 | 167,404 | 156 |
| 207 more | 1,590,270 | | 5,279,968 | 8,740 |

## By crate that causes it (the standard library's generics count for the crate whose types they are for)

| | packed | % of all | bytes | functions |
|---|---:|---:|---:|---:|
| `bae_ui_motion` | 1,148,460 | 10.4 | 3,675,788 | 4,018 |
| `bae_model` | 769,392 | 7.0 | 3,107,776 | 4,068 |
| `bae` | 598,737 | 5.4 | 1,744,600 | 946 |
| `bae_render` | 563,526 | 5.1 | 1,591,184 | 1,353 |
| `bae_effects` | 557,891 | 5.0 | 1,780,600 | 1,617 |
| `loro_internal` | 438,184 | 4.0 | 1,356,380 | 1,192 |
| `C and system` | 387,462 | 3.5 | 1,174,288 | 2,633 |
| `bae_media` | 332,606 | 3.0 | 1,011,524 | 1,014 |
| `bae_anim` | 325,276 | 2.9 | 951,832 | 930 |
| `bae_ui` | 299,836 | 2.7 | 1,056,200 | 1,957 |
| `naga` | 287,025 | 2.6 | 1,153,640 | 1,366 |
| `bae_interop_ae` | 265,867 | 2.4 | 752,976 | 757 |
| `egui` | 251,640 | 2.3 | 809,704 | 1,112 |
| `serde_json` | 248,367 | 2.2 | 1,157,216 | 1,836 |
| `bae_sync` | 225,230 | 2.0 | 797,672 | 1,145 |
| `bae_interop_ai` | 198,024 | 1.8 | 549,060 | 450 |
| `bae_motion` | 183,060 | 1.7 | 766,808 | 1,564 |
| `wgpu_core` | 177,784 | 1.6 | 716,632 | 960 |
| `harfrust` | 138,855 | 1.3 | 384,608 | 326 |
| `read_fonts` | 134,381 | 1.2 | 368,672 | 534 |
| `bae_plugin` | 130,026 | 1.2 | 409,148 | 393 |
| `core` | 128,958 | 1.2 | 503,728 | 1,411 |
| `bae_text` | 121,848 | 1.1 | 326,332 | 263 |
| `bae_extendscript` | 115,955 | 1.0 | 406,216 | 691 |
| `bae_aex` | 111,219 | 1.0 | 305,584 | 273 |
| `skrifa` | 101,443 | 0.9 | 246,932 | 173 |
| `bae_aex_host` | 100,202 | 0.9 | 390,824 | 346 |
| `bae_script` | 99,910 | 0.9 | 388,236 | 378 |
| `zune_jpeg` | 97,315 | 0.9 | 421,816 | 230 |
| `exr` | 85,087 | 0.8 | 262,824 | 174 |
| `zip` | 77,609 | 0.7 | 220,156 | 182 |
| `bae_agent` | 72,605 | 0.7 | 237,964 | 310 |
| `bae_vector` | 65,859 | 0.6 | 194,768 | 185 |
| `wgpu` | 65,309 | 0.6 | 214,168 | 263 |
| `generic_btree` | 63,933 | 0.6 | 231,788 | 221 |
| `epaint` | 62,947 | 0.6 | 187,380 | 174 |
| `bae_package` | 62,223 | 0.6 | 202,540 | 265 |
| `alloc` | 60,865 | 0.6 | 336,960 | 1,279 |
| `bae_color` | 57,755 | 0.5 | 166,104 | 163 |
| `std` | 55,270 | 0.5 | 299,240 | 730 |
| 218 more | 1,793,301 | | 6,513,668 | 11,942 |

## By kind

| | packed | % of all | bytes | functions |
|---|---:|---:|---:|---:|
| `other` | 7,762,385 | 70.2 | 23,107,168 | 23,147 |
| `closures` | 1,213,201 | 11.0 | 4,184,304 | 6,542 |
| `serde read` | 540,026 | 4.9 | 2,299,344 | 3,056 |
| `iterator adapters` | 348,258 | 3.1 | 1,062,072 | 1,948 |
| `sort` | 287,563 | 2.6 | 1,205,412 | 1,388 |
| `fmt` | 209,782 | 1.9 | 1,398,556 | 3,500 |
| `drop glue` | 179,415 | 1.6 | 1,063,564 | 4,555 |
| `btree` | 162,405 | 1.5 | 671,816 | 1,303 |
| `hashbrown` | 105,241 | 1.0 | 900,444 | 1,207 |
| `serde write` | 101,797 | 0.9 | 548,960 | 830 |
| `clone` | 87,895 | 0.8 | 270,656 | 372 |
| `json schema` | 56,801 | 0.5 | 550,736 | 1,114 |
| `raw_vec growth` | 4,963 | 0.0 | 104,360 | 819 |
| `FnOnce shims` | 1,510 | 0.0 | 6,144 | 43 |

## Most code in copies of one generic function

| | packed | % of all | bytes | functions |
|---|---:|---:|---:|---:|
| `<_ as bae_model::command::DynCommand>::run_json` | 204,920 | 1.9 | 685,604 | 194 |
| `<_ as core::ops::function::FnOnce<..>>::call_once::{shim:vtable#0}` | 182,553 | 1.7 | 667,908 | 1,877 |
| `core::ptr::drop_glue::<..>` | 179,415 | 1.6 | 1,063,564 | 4,555 |
| `std::sys::backtrace::__rust_begin_short_backtrace::<..>` | 173,964 | 1.6 | 491,236 | 192 |
| `<_ as core::fmt::Debug>::fmt` | 152,072 | 1.4 | 1,077,040 | 2,380 |
| `<_ as core::iter::traits::iterator::Iterator>::next` | 148,797 | 1.3 | 430,024 | 619 |
| `<_ as serde_core::de::DeserializeSeed>::deserialize::<..>` | 135,090 | 1.2 | 574,220 | 319 |
| `<_ as bae_ui::panel::Panel>::ui` | 115,285 | 1.0 | 308,528 | 46 |
| `<_ as bae_effects::target::TargetEffect>::encode` | 108,981 | 1.0 | 311,212 | 68 |
| `core::slice::sort::stable::quicksort::quicksort::<..>` | 101,479 | 0.9 | 432,224 | 190 |
| `<_ as core::clone::Clone>::clone` | 80,995 | 0.7 | 242,616 | 366 |
| `<_ as serde_core::de::Deserializer>::deserialize_struct::<..>` | 66,766 | 0.6 | 245,284 | 83 |
| `core::slice::sort::unstable::quicksort::quicksort::<..>` | 55,750 | 0.5 | 151,924 | 68 |
| `<hashbrown::raw::RawTable<..>>::reserve_rehash::<..>` | 54,648 | 0.5 | 642,408 | 543 |
| `<_ as core::ops::function::FnOnce<..>>::call_once` | 53,307 | 0.5 | 196,228 | 484 |
| `core::slice::sort::stable::drift::sort::<..>` | 49,593 | 0.4 | 284,156 | 190 |
| `<_ as serde_core::ser::Serialize>::serialize::<..>` | 48,708 | 0.4 | 231,696 | 142 |
| `<_ as alloc::vec::spec_from_iter_nested::SpecFromIterNested<..>>::from_iter` | 48,602 | 0.4 | 171,856 | 413 |
| `<_ as serde_core::de::Deserializer>::deserialize_seq::<..>` | 48,494 | 0.4 | 177,692 | 114 |
| `<std::sync::once::Once>::call_once_force::<..>::{closure#0}` | 45,997 | 0.4 | 137,816 | 167 |
| `<alloc::collections::btree::map::BTreeMap<..>>::insert` | 41,672 | 0.4 | 146,788 | 91 |
| `<_ as serde_core::de::Deserialize>::deserialize::<..>` | 41,076 | 0.4 | 185,696 | 200 |
| `<_ as core::fmt::Display>::fmt` | 40,866 | 0.4 | 149,016 | 523 |
| `<_ as serde_core::de::Deserializer>::deserialize_any::<..>` | 39,602 | 0.4 | 126,568 | 39 |
| `<_ as serde_core::de::Visitor>::visit_map::<..>` | 37,366 | 0.3 | 136,776 | 17 |
| `<_ as bae_model::command::Command>::run` | 36,677 | 0.3 | 111,776 | 35 |
| `bae_ui::dialog::with_contents::<..>::{closure#0}` | 33,549 | 0.3 | 150,200 | 334 |
| `<_ as serde_core::de::Visitor>::visit_enum::<..>` | 32,403 | 0.3 | 165,480 | 132 |
| `<alloc::sync::Arc<..>>::drop_slow` | 30,695 | 0.3 | 187,208 | 562 |
| `<_ as bae_app::builder::AppModule>::build` | 28,672 | 0.3 | 88,040 | 14 |
| `<_ as bae_ui::dialog::DialogHost>::ui` | 26,277 | 0.2 | 77,032 | 9 |
| `<zip::write::GenericZipWriter<..>>::switch_to` | 25,854 | 0.2 | 75,916 | 2 |
| `<_ as serde_core::de::Deserializer>::deserialize_map::<..>` | 25,447 | 0.2 | 77,112 | 25 |
| `<_ as bae_effects::target::TargetEffect>::encode::{closure#0}` | 25,031 | 0.2 | 63,668 | 16 |
| `<_ as core::ops::drop::Drop>::drop` | 24,809 | 0.2 | 161,500 | 572 |
| `<_ as core::iter::traits::iterator::Iterator>::try_fold::<..>` | 24,143 | 0.2 | 73,320 | 186 |
| `bae_ui::dialog::show_window::<..>::{closure#0}` | 23,896 | 0.2 | 80,392 | 72 |
| `<_ as schemars::JsonSchema>::json_schema` | 23,652 | 0.2 | 259,800 | 228 |
| `<_ as rquickjs_core::value::function::ffi::RustFunc>::call` | 21,882 | 0.2 | 74,060 | 43 |
| `<hashbrown::map::HashMap<..>>::insert` | 21,689 | 0.2 | 104,044 | 183 |
| 1,560 more | 1,672,457 | | 7,235,552 | 17,172 |

## Largest functions

| | packed | % of all | bytes | functions |
|---|---:|---:|---:|---:|
| `<bae_ui_motion::viewer::CompositionViewer as bae_ui::panel::Panel>::ui` | 50,978 | 0.5 | 128,140 | 1 |
| `bae_render::exec::execute` | 41,239 | 0.4 | 95,512 | 1 |
| `<bae::ui::workspace::Workspace>::frame_ui` | 32,092 | 0.3 | 84,088 | 1 |
| `bae_interop_ai::native::read` | 31,532 | 0.3 | 74,020 | 1 |
| `bae::startup::run` | 30,592 | 0.3 | 88,060 | 1 |
| `<bae::document::Document>::write_aep_with::<bae_ui_motion::dialogs::ae_import::ae_effect_lookup::{closure#0}>` | 27,904 | 0.3 | 60,072 | 1 |
| `<bae::shell::Shell as winit::application::ApplicationHandler<bae::shell::UserEvent>>::about_to_wait` | 27,121 | 0.2 | 77,932 | 1 |
| `bae_effects::registry::{closure#0}` | 25,038 | 0.2 | 108,396 | 1 |
| `bae_ui_motion::actions::act` | 22,969 | 0.2 | 85,664 | 1 |
| `bae_ui_motion::viewer::select_tool::frame` | 18,916 | 0.2 | 50,216 | 1 |
| `<bae::shell::Shell>::redraw` | 18,760 | 0.2 | 48,464 | 1 |
| `<bae_ui_motion::layer_panel::LayerPanel as bae_ui::panel::Panel>::ui` | 18,543 | 0.2 | 45,236 | 1 |
| `<skrifa::outline::glyf::hint::engine::Engine>::run` | 17,977 | 0.2 | 42,176 | 1 |
| `<bae::document::Document>::pump_sync` | 17,628 | 0.2 | 45,688 | 1 |
| `<egui::context::ContextImpl>::begin_pass` | 17,604 | 0.2 | 41,964 | 1 |
| `<bae_ui_motion::timeline::TimelinePanel>::row_ui` | 17,242 | 0.2 | 48,656 | 1 |
| `<bae_ui_motion::graph::GraphEditor>::ui` | 16,893 | 0.2 | 43,760 | 1 |
| `bae_media::prores::decode_slice` | 16,851 | 0.2 | 40,768 | 1 |
| `_JS_CallInternal` | 16,786 | 0.2 | 66,580 | 1 |
| `<zip::write::GenericZipWriter<std::fs::File>>::switch_to` | 16,616 | 0.2 | 44,900 | 1 |
| `bae_text::layout::shape_paragraph` | 15,274 | 0.1 | 33,728 | 1 |
| `bae_script::host::answer` | 14,774 | 0.1 | 49,188 | 1 |
| `<bae_ui_motion::timeline::TimelinePanel>::contents` | 14,577 | 0.1 | 39,172 | 1 |
| `wgpu_core::command::render::encode_render_pass` | 14,528 | 0.1 | 36,260 | 1 |
| `bae_interop_ae::import::plan_import` | 14,393 | 0.1 | 33,384 | 1 |
| `<<bae_model::text::TextDocument as serde_core::de::Deserialize>::deserialize::__Visitor as serde_core::de::Visitor>::visit_map::<&mut serde::private::` | 14,203 | 0.1 | 44,344 | 3 |
| `bae::shell::run` | 14,157 | 0.1 | 41,824 | 1 |
| `parley::builder::build_into_layout::<()>` | 13,933 | 0.1 | 28,416 | 1 |
| `<bae_render::graph::Builder>::plan_layer` | 13,526 | 0.1 | 29,700 | 1 |
| `<naga::valid::Validator>::validate_impl` | 13,514 | 0.1 | 35,200 | 1 |
| `bae_ui_motion::effects::controls::param_row` | 12,728 | 0.1 | 31,380 | 1 |
| `bae_effects::categories::simulation::particles::shatter::render` | 12,726 | 0.1 | 29,104 | 1 |
| `<bae_extendscript::vm::Vm>::step` | 12,050 | 0.1 | 31,936 | 1 |
| `<bae_media::sequence::ImageSequenceSource>::frame_gpu` | 11,836 | 0.1 | 27,472 | 1 |
| `<bae_render::anim::AnimEvaluator>::convert_nested` | 11,432 | 0.1 | 27,292 | 1 |
| `bae_render::exec::mesh::encode` | 11,279 | 0.1 | 25,024 | 1 |
| `<bae_ui_motion::MotionUiModule as bae_app::builder::AppModule>::build` | 11,158 | 0.1 | 30,748 | 1 |
| `<bae_vector::scene::Builder>::apply` | 10,998 | 0.1 | 28,632 | 1 |
| `<naga::back::msl::writer::Writer<alloc::string::String>>::write_functions` | 10,890 | 0.1 | 36,768 | 1 |
| `<bae_render::graph::Builder>::group_3d` | 10,749 | 0.1 | 23,212 | 1 |
| 45,697 more | 10,319,237 | | 35,390,460 | 49,782 |

