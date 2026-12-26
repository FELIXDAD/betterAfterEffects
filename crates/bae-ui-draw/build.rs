//! Packs what is in the windows of the workspace (`windows/`, docs/spec/table-windows.md).

#[path = "../bae-gpu/build_pack.rs"]
mod build_pack;

fn main() {
    let mut files = build_pack::Files::default();
    files.add_texts("windows", |p| p.extension().is_some_and(|e| e == "txt"));
    files.write("windows.bin");
}
