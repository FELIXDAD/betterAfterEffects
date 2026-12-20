use bae_interop_ae::aep::{patch, save_aep};
use std::fs;

fn chunk(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut data = [tag.as_slice(), &(body.len() as u32).to_be_bytes(), body].concat();
    if body.len() % 2 == 1 {
        data.push(0x51);
    }
    data
}
fn group(tag: &[u8; 4], content: &[u8]) -> Vec<u8> {
    chunk(b"LIST", &[tag.as_slice(), content].concat())
}
fn file(content: &[u8]) -> Vec<u8> {
    chunk(b"RIFX", &[b"Egg!".as_slice(), content].concat())
}
fn layer(id: u32, flags: u8, name: &str, private: &[u8]) -> Vec<u8> {
    let mut ldta = [0; 164];
    ldta[..4].copy_from_slice(&id.to_be_bytes());
    ldta[39] = flags;
    group(
        b"Layr",
        &[
            chunk(b"ldta", &ldta),
            private.to_vec(),
            chunk(b"Utf8", name.as_bytes()),
        ]
        .concat(),
    )
}

#[test]
fn edits_only_the_target_id_and_preserves_padding_flags_and_trailer() {
    let unknown = chunk(b"ZZZZ", b"odd");
    let src = |name: &str, flags: u8| {
        [
            file(
                &[
                    layer(10, 1, "A", &[]),
                    layer(4, flags, name, &unknown),
                    unknown.clone(),
                ]
                .concat(),
            ),
            b"trailer".to_vec(),
        ]
        .concat()
    };
    let base = file(&layer(4, 1, "B", &[]));
    let change = file(&layer(4, 0, "Longer", &[]));
    assert_eq!(
        patch(&src("B", 0x81), &base, &base).unwrap(),
        src("B", 0x81)
    );
    assert_eq!(
        patch(&src("B", 0x81), &base, &change).unwrap(),
        src("Longer", 0x80)
    );
    assert!(patch(&src("B", 1)[..29], &base, &change).is_err());
}

#[test]
fn reordering_keeps_each_layers_unknown_data() {
    let source = |id| layer(id, 1, "same", &chunk(b"test", &[id as u8]));
    let a = layer(1, 1, "same", &[]);
    let b = layer(2, 1, "same", &[]);
    assert_eq!(
        patch(
            &file(&[source(1), source(2)].concat()),
            &file(&[a.clone(), b.clone()].concat()),
            &file(&[b, a].concat())
        )
        .unwrap(),
        file(&[source(2), source(1)].concat())
    );
}

#[test]
fn new_layer_gets_the_host_view_records_before_existing_layer() {
    let first = layer(1, 1, "first", &[]);
    let new = layer(2, 1, "new", &[]);
    let camera = group(b"DLay", &[]);
    let view = chunk(b"fvdv", &[0; 4]);
    let full_view = [group(b"Ewst", &[]), view.clone()].concat();
    let project = |prefix: &[u8], v: &[u8]| file(&[prefix, &first, v, &camera, v].concat());
    let add = |v: &[u8]| [new.as_slice(), v].concat();
    let result = patch(
        &project(&[], &full_view),
        &project(&[], &view),
        &project(&add(&view), &view),
    )
    .unwrap();
    assert_eq!(result, project(&add(&full_view), &full_view));
}

#[test]
fn backup_is_exact_and_stale_or_failed_writes_do_not_replace_the_target() {
    let dir = std::env::temp_dir().join(format!("bae-save-aep-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("Example.aep");
    let a = file(&layer(1, 0, "A", &[]));
    let b = file(&layer(1, 1, "B", &[]));
    assert!(save_aep(&path, &a, None).unwrap().is_none());
    assert!(save_aep(&path, &b, Some(&b)).is_err());
    assert!(save_aep(&path, b"bad", Some(&a)).is_err());
    assert_eq!(fs::read(&path).unwrap(), a);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    let backup = save_aep(&path, &b, Some(&a)).unwrap().unwrap();
    assert!(
        backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("BAE 备份")
    );
    assert_eq!(fs::read(&backup).unwrap(), a);
    assert_eq!(fs::read(&path).unwrap(), b);
    fs::remove_file(&path).unwrap();
    assert!(save_aep(&path, &b, Some(&a)).is_err());
    fs::remove_file(backup).unwrap();
    fs::remove_dir(dir).unwrap();
}

/// An AE project on a share without `F_FULLFSYNC` (macOS's SMB client,
/// #1188): saved and backed up through the plain sync; a disk error from the
/// sync still fails the save and leaves the project and no temporary file.
#[test]
fn an_aep_saves_on_a_share_without_a_full_sync() {
    use bae_model::durable::fallbacks;
    use bae_model::durable::fault::{SyncFault, set_full_sync};
    let dir = tempfile_dir("bae-save-aep-share");
    let path = dir.join("Example.aep");
    let a = file(&layer(1, 0, "A", &[]));
    let b = file(&layer(1, 1, "B", &[]));
    let before = fallbacks();
    set_full_sync(Some(SyncFault::Unsupported));
    let first = save_aep(&path, &a, None);
    let second = save_aep(&path, &b, Some(&a));
    set_full_sync(None);
    assert!(first.unwrap().is_none());
    let backup = second.unwrap().unwrap();
    assert!(fallbacks() > before, "the plain sync was not used");
    assert_eq!(fs::read(&path).unwrap(), b);
    assert_eq!(fs::read(&backup).unwrap(), a);
    fs::remove_file(&backup).unwrap();

    set_full_sync(Some(SyncFault::DiskError));
    let failed = save_aep(&path, &a, Some(&b));
    set_full_sync(None);
    assert!(failed.is_err(), "a disk error did not fail the save");
    assert_eq!(fs::read(&path).unwrap(), b);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

fn tempfile_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    dir
}
