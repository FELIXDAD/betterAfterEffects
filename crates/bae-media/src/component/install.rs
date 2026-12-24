//! Windows component installation is opt-in. Verify the entire archive before
//! parsing it, stage only the four shared libraries and legal notice,
//! then publish the directory in one rename.
use sha2::{Digest, Sha256};
use std::os::windows::process::CommandExt as _;
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    process::Command,
};

// BtbN's retained 2026-11-30 Windows x64 shared LGPL release, FFmpeg 8.1.3.
// Pin the asset itself, never the rotating "latest" build.
const URL: &str = "https://api.github.com/repos/BtbN/FFmpeg-Builds/releases/assets/812654102";
const LENGTH: u64 = 81_589_449;
const DIGEST: &str = "ee25bbe9f737686b2184ff119cada3f3db3371e73d9a5839c63feaee84537d4e";
const FILES: &[&str] = &[
    "bin/avcodec-62.dll",
    "bin/avutil-60.dll",
    "bin/avformat-62.dll",
    "bin/swresample-6.dll",
    "LICENSE.txt",
];

fn verify(path: &Path) -> io::Result<()> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16384];
    if file.metadata()?.len() != LENGTH {
        return Err(io::Error::other("Incomplete decoder download"));
    }
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let mut digest = String::with_capacity(64);
    for b in hasher.finalize() {
        use std::fmt::Write as _;
        write!(digest, "{b:02x}").unwrap();
    }
    if digest != DIGEST {
        return Err(io::Error::other("Decoder archive integrity check failed"));
    }
    Ok(())
}

fn unpack(path: &Path, output: &Path) -> io::Result<()> {
    verify(path)?;
    let archive = bae_model::project::open_zip(fs::File::open(path)?);
    let mut archive = archive.map_err(io::Error::other)?;
    fs::create_dir_all(output.join("bin"))?;
    for &name in FILES {
        let entry = archive
            .file_names()
            .filter_map(Result::ok)
            .find(|s| s.split_once('/').is_some_and(|(_, tail)| tail == name))
            .map(|s| s.into_owned())
            .ok_or_else(|| io::Error::other("Missing decoder file"))?;
        let mut item = archive.by_name(&entry).map_err(io::Error::other)?;
        let mut out = fs::File::create_new(output.join(name))?;
        io::copy(&mut item, &mut out)?;
        out.flush()?;
    }
    Ok(())
}

/// Download on a worker thread after explicit confirmation in the import dialog.
pub fn install() -> io::Result<()> {
    if super::installed() {
        return Ok(());
    }
    let output =
        super::directory().ok_or_else(|| io::Error::other("Missing component directory"))?;
    let parent = output.parent().unwrap();
    fs::create_dir_all(parent)?;
    let tmp = tempfile::tempdir_in(parent)?;
    let archive = tmp.path().join("decoder.zip");
    let staged = tmp.path().join("ffmpeg");
    let curl = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| io::Error::other("Missing system directory"))?
        .join("System32/curl.exe");
    let result = Command::new(curl)
        .creation_flags(0x0800_0000)
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            "=https",
            "--connect-timeout",
            "15",
            "--max-time",
            "300",
            "--max-filesize",
            &LENGTH.to_string(),
            "-H",
            "Accept: application/octet-stream",
            "-o",
        ])
        .arg(&archive)
        .arg(URL)
        .status()?;
    if !result.success() {
        return Err(io::Error::other("Decoder download failed"));
    }
    unpack(&archive, &staged)?;
    if output.is_dir() && output.read_dir()?.next().is_none() {
        fs::remove_dir(&output)?
    }
    fs::rename(staged, output)?;
    if !super::installed() {
        return Err(io::Error::other(
            "Cannot load the installed decoder libraries",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncated_component_never_installs() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("invalid.zip");
        fs::write(&file, b"PK").unwrap();
        let output = temp.path().join("ffmpeg");
        assert!(unpack(&file, &output).is_err());
        assert!(!output.exists());
    }
}
