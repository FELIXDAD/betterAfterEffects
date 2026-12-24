//! In the window nobody waits for the fonts. (A test of its own: it is so for the whole process.)

use bae_text::{FontMatch, FontSystem};

/// A font in a folder of `BAE_FONTS`: not found until the fonts were read, and then without asking
/// anybody to look again.
#[test]
fn a_font_that_is_not_read_yet_is_not_waited_for() {
    let mut fonts = FontSystem::new();
    let Some((arial, _)) = fonts.font_file("ArialMT") else {
        eprintln!("skipped: needs Arial");
        return;
    };
    let mut data = std::fs::read(arial).unwrap();
    for (from, to) in [
        (&b"Arial"[..], &b"Zrial"[..]),
        (b"\0A\0r\0i\0a\0l", b"\0Z\0r\0i\0a\0l"),
    ] {
        for at in 0..data.len() - from.len() {
            if data[at..].starts_with(from) {
                data[at..at + to.len()].copy_from_slice(to);
            }
        }
    }
    let dir = std::env::temp_dir().join(format!("bae-fonts-later-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("zrial.ttf"), data).unwrap();
    // SAFETY: this is the only test in the process, and no other thread is there yet.
    unsafe { std::env::set_var(bae_text::FONT_FOLDERS, &dir) };

    bae_text::fonts_may_come_later();
    let version = bae_text::fonts_version();
    assert_eq!(fonts.resolve("ZrialMT"), FontMatch::Missing);
    assert_eq!(fonts.resolve("NoSuchFont-Regular"), FontMatch::Missing);
    assert!(matches!(fonts.resolve("Arial"), FontMatch::Found(_)));
    assert_eq!(bae_text::fonts_version(), version, "nobody looked for them");
    std::thread::spawn(bae_text::read_font_names)
        .join()
        .unwrap();
    assert_ne!(
        bae_text::fonts_version(),
        version,
        "texts are laid out again"
    );
    assert!(matches!(fonts.resolve("ZrialMT"), FontMatch::Found(_)));
    assert_eq!(fonts.resolve("NoSuchFont-Regular"), FontMatch::Missing);
    // Now it is known what is missing: nothing is laid out again for that.
    let version = bae_text::fonts_version();
    bae_text::read_font_names();
    assert_eq!(bae_text::fonts_version(), version);
    std::fs::remove_dir_all(&dir).unwrap();
}
