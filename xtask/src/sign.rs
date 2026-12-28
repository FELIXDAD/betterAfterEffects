//! `cargo xtask update-key`, `cargo xtask sign` and `cargo xtask verify`: the signatures BAE
//! checks before it installs a package by itself (`crates/bae-update`).
//!
//! The private key is a file outside the repository, readable by its owner only. It is never
//! printed, and nothing here copies it.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};

// (The very file BAE reads them with, without the rest of that crate.)
#[path = "../../crates/bae-update/src/signature.rs"]
mod signature;

use signature::{Statement, from_hex, measure, public_key, to_hex};

/// The keys BAE has.
const KEYS: &str = include_str!("../../crates/bae-update/src/keys.rs");

const USAGE: &str = "\
Usage: cargo xtask update-key [--key <file>]
       cargo xtask sign <package>... [--from <packages>]... [--key <file>]
       cargo xtask verify <package>...

update-key  makes the key that signs BAE's packages, and prints the public half for
            crates/bae-update/src/keys.rs; of a key that is there it only prints that
sign        writes <package>.sig beside each package, to be uploaded with it. The product and
            the version are read from the file name: BAE-0.2.7-x86_64-windows.zip. Nothing is
            signed with a key that BAE does not have in keys.rs: nobody could install it.
            --from: earlier packages, or folders with some; for each version of the same kind a
            small package is made (BAE-0.2.8-from-0.2.7-x86_64-windows.zip), tried and signed,
            too. Upload all of them. The last three versions are enough: older ones take the
            whole package by themselves
verify      looks at <package>.sig beside each package as BAE does, with the keys BAE has: it is
            there, it holds, and it is of this very package. Says of each one that fails why. It
            does not need the private key

The private key is ~/.config/bae-release/ed25519 unless --key names another file.
";

struct Arguments {
    key: PathBuf,
    packages: Vec<PathBuf>,
    from: Vec<PathBuf>,
}

fn arguments(args: Vec<String>) -> Result<Option<Arguments>> {
    let (mut key, mut packages, mut from) = (None, Vec::new(), Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--key" => key = Some(PathBuf::from(args.next().context("--key needs a file")?)),
            "--from" => from.push(args.next().context("--from needs packages")?.into()),
            other if other.starts_with('-') => bail!("unknown option `{other}`\n\n{USAGE}"),
            package => packages.push(package.into()),
        }
    }
    let key = match key {
        Some(key) => key,
        None => PathBuf::from(std::env::var_os("HOME").context("no home folder: name the --key")?)
            .join(".config/bae-release/ed25519"),
    };
    Ok(Some(Arguments {
        key,
        packages,
        from,
    }))
}

pub fn key(args: Vec<String>) -> Result<()> {
    let Some(arguments) = arguments(args)? else {
        print!("{USAGE}");
        return Ok(());
    };
    ensure!(arguments.packages.is_empty(), "{USAGE}");
    let file = &arguments.key;
    if !file.exists() {
        make(file)?;
        eprintln!(
            "The key is {}. Keep a copy somewhere safe: without it no update can be signed.",
            file.display()
        );
    }
    println!("{}", to_hex(&public_key(read(file)?)));
    Ok(())
}

/// A new key, 32 random bytes, for its owner only from the first moment.
fn make(file: &Path) -> Result<()> {
    let mut seed = [0; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut seed))
        .context("no random numbers here: make the key on a Mac")?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
        only_mine(folder, 0o700)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut to = options.open(file)?;
    writeln!(to, "{}", to_hex(&seed))?;
    to.sync_all()?;
    Ok(())
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn only_mine(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
    Ok(())
}

fn read(file: &Path) -> Result<[u8; 32]> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(file)
            .with_context(|| format!("no key at {}", file.display()))?
            .permissions()
            .mode();
        ensure!(
            mode & 0o077 == 0,
            "others can read {}: chmod 600 it",
            file.display()
        );
    }
    let text = fs::read_to_string(file).with_context(|| format!("no key at {}", file.display()))?;
    let seed = from_hex(text.trim()).and_then(|seed| seed.try_into().ok());
    seed.with_context(|| format!("{} is not a key", file.display()))
}

pub fn sign(args: Vec<String>) -> Result<()> {
    // (Or the one of a BAE that was compiled to try this, see keys.rs.)
    let trying = std::env::var("BAE_UPDATE_KEY").unwrap_or_default();
    sign_known(args, &format!("{KEYS}\"{trying}\""))
}

/// [`sign`], `known` being the keys that BAE has.
fn sign_known(args: Vec<String>, known: &str) -> Result<()> {
    let Some(arguments) = arguments(args)? else {
        print!("{USAGE}");
        return Ok(());
    };
    ensure!(!arguments.packages.is_empty(), "{USAGE}");
    let seed = read(&arguments.key)?;
    let public = to_hex(&public_key(seed));
    ensure!(
        known.contains(&format!("\"{public}\"")),
        "BAE does not know this key: put {public} into crates/bae-update/src/keys.rs, or name the right --key"
    );
    let mut packages = Vec::new();
    for package in arguments.packages {
        let small = match arguments.from.is_empty() {
            true => Vec::new(),
            false => crate::delta::make(&package, &arguments.from)?,
        };
        packages.push(package);
        packages.extend(small);
    }
    for package in &packages {
        let file = package
            .file_name()
            .and_then(|n| n.to_str())
            .context("a package without a name")?;
        let (product, version) =
            named(file).with_context(|| format!("{file} does not say which version it is"))?;
        let (size, sha256) = measure(package).with_context(|| package.display().to_string())?;
        let statement = Statement {
            product,
            version,
            file: file.to_owned(),
            size,
            sha256,
        };
        let signed = statement.sign(seed);
        ensure!(
            Statement::read(&signed, &[public_key(seed)]).as_ref() == Some(&statement),
            "the signature of {file} does not hold"
        );
        let to = package.with_file_name(format!("{file}.sig"));
        fs::write(&to, signed)?;
        println!(
            "{} {}: {}",
            statement.product,
            statement.version,
            to.display()
        );
    }
    Ok(())
}

/// Before packages are uploaded, and after: BAE would install each of them.
pub fn verify(args: Vec<String>) -> Result<()> {
    verify_known(args, &known_keys(KEYS))
}

/// [`verify`], `known` being the keys that BAE has.
fn verify_known(args: Vec<String>, known: &[[u8; 32]]) -> Result<()> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{USAGE}");
        return Ok(());
    }
    ensure!(
        !args.is_empty() && !args.iter().any(|arg| arg.starts_with('-')),
        "{USAGE}"
    );
    let mut bad = Vec::new();
    for package in args.iter().map(Path::new) {
        match holds(package, known) {
            Ok(statement) => println!("{}: signed, {} bytes", statement.file, statement.size),
            Err(why) => bad.push(format!("{}: {why:#}", package.display())),
        }
    }
    ensure!(
        bad.is_empty(),
        "BAE would not install these:\n{}",
        bad.join("\n")
    );
    Ok(())
}

/// The keys in the text of `keys.rs`: whatever is 64 hexadecimal digits in quotes.
fn known_keys(text: &str) -> Vec<[u8; 32]> {
    text.split('"')
        .filter_map(|word| from_hex(word)?.try_into().ok())
        .collect()
}

/// What BAE asks of a package before it installs it.
fn holds(package: &Path, known: &[[u8; 32]]) -> Result<Statement> {
    let file = package
        .file_name()
        .and_then(|n| n.to_str())
        .context("a package without a name")?;
    let (product, version) = named(file).context("its name does not say which version it is")?;
    let signed = fs::read_to_string(package.with_file_name(format!("{file}.sig")))
        .with_context(|| format!("cannot read {file}.sig"))?;
    let statement = Statement::read(&signed, known)
        .context("its signature does not hold with the keys BAE has")?;
    let of = (&*statement.product, &*statement.version, &*statement.file);
    ensure!(
        of == (&*product, &*version, file),
        "its signature is of another package, {}",
        statement.file
    );
    ensure!(
        statement.is_of(package)?,
        "it is not the file that was signed"
    );
    Ok(statement)
}

/// `BAE-CLI` and `0.2.7` of `BAE-CLI-0.2.7-windows-x64.zip`.
pub fn named(file: &str) -> Option<(String, String)> {
    let mut at = 0;
    for part in file.split('-') {
        let numbers: Vec<&str> = part.split('.').collect();
        let number = |n: &&str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
        if at > 0 && numbers.len() == 3 && numbers.iter().all(number) {
            return Some((file[..at - 1].to_owned(), part.to_owned()));
        }
        at += part.len() + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_say_what_they_are() {
        let of = |file| named(file).map(|(p, v)| format!("{p} {v}"));
        assert_eq!(of("BAE-0.2.7-x86_64-windows.zip").unwrap(), "BAE 0.2.7");
        assert_eq!(of("BAE-0.2.7-aarch64-macos.dmg").unwrap(), "BAE 0.2.7");
        assert_eq!(
            of("BAE-CLI-0.2.7-windows-x64.zip").unwrap(),
            "BAE-CLI 0.2.7"
        );
        assert_eq!(of("0.2.7-x.zip"), None);
        assert_eq!(of("BAE-nightly.zip"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_key_is_made_once_and_signs() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new/ed25519");
        let key_file = file.to_str().unwrap().to_owned();
        key(vec!["--key".into(), key_file.clone()]).unwrap();
        let seed = read(&file).unwrap();
        key(vec!["--key".into(), key_file.clone()]).unwrap();
        assert_eq!(read(&file).unwrap(), seed);
        let package = folder.path().join("BAE-0.2.7-x86_64-windows.zip");
        fs::write(&package, "a package").unwrap();
        let arguments = vec![
            package.to_str().unwrap().into(),
            "--key".into(),
            key_file.clone(),
        ];
        let refused = sign(arguments.clone()).unwrap_err().to_string();
        assert!(refused.contains("does not know this key"), "{refused}");
        let known = format!("\"{}\"", to_hex(&public_key(seed)));
        sign_known(arguments, &known).unwrap();
        let signed =
            fs::read_to_string(package.with_file_name("BAE-0.2.7-x86_64-windows.zip.sig")).unwrap();
        let statement = Statement::read(&signed, &[public_key(seed)]).unwrap();
        assert_eq!((statement.version.as_str(), statement.size), ("0.2.7", 9));
        assert!(!signed.contains(&to_hex(&seed)));
        only_mine(&file, 0o644).unwrap();
        assert!(
            read(&file)
                .unwrap_err()
                .to_string()
                .contains("others can read")
        );
    }

    /// Each way a package can be wrong is said, with its name; the good one is not.
    #[test]
    fn what_bae_would_not_install_is_said() {
        let folder = tempfile::tempdir().unwrap();
        let (seed, other) = ([7; 32], [8; 32]);
        let known = known_keys(&format!("// \"no\"\n\"{}\",", to_hex(&public_key(seed))));
        assert_eq!(known, [public_key(seed)]);
        let packed = |file: &str, says: &str, key: Option<[u8; 32]>| {
            let package = folder.path().join(file);
            fs::write(&package, file).unwrap();
            let (size, sha256) = measure(&package).unwrap();
            let (product, version) = named(says).unwrap();
            let file = says.to_owned();
            let statement = Statement {
                product,
                version,
                file,
                size,
                sha256,
            };
            if let Some(key) = key {
                fs::write(format!("{}.sig", package.display()), statement.sign(key)).unwrap();
            }
            package.to_str().unwrap().to_owned()
        };
        let whole = "BAE-0.2.8-x86_64-windows.zip";
        let small = "BAE-0.2.8-from-0.2.7-x86_64-windows.zip";
        let good = [
            packed(whole, whole, Some(seed)),
            packed(small, small, Some(seed)),
        ];
        verify_known(good.to_vec(), &known).unwrap();

        let unsigned = packed("BAE-0.2.1-x.zip", "BAE-0.2.1-x.zip", None);
        let strange = packed("BAE-0.2.2-x.zip", "BAE-0.2.2-x.zip", Some(other));
        let renamed = packed("BAE-0.2.3-x.zip", "BAE-0.2.2-x.zip", Some(seed));
        let changed = packed("BAE-0.2.4-x.zip", "BAE-0.2.4-x.zip", Some(seed));
        // (One byte, and as long as before.)
        fs::write(&changed, "BAE-0.2.4-x.zib").unwrap();
        let all = vec![good[0].clone(), unsigned, strange, renamed, changed];
        let said = verify_known(all, &known).unwrap_err().to_string();
        let lines: Vec<&str> = said.lines().skip(1).collect();
        let whys = [
            ("BAE-0.2.1-x.zip: ", "cannot read BAE-0.2.1-x.zip.sig"),
            ("BAE-0.2.2-x.zip: ", "does not hold"),
            ("BAE-0.2.3-x.zip: ", "of another package, BAE-0.2.2-x.zip"),
            ("BAE-0.2.4-x.zip: ", "not the file that was signed"),
        ];
        assert_eq!(lines.len(), whys.len(), "{said}");
        for (line, (package, why)) in lines.iter().zip(whys) {
            assert!(line.contains(package) && line.contains(why), "{line}");
        }
        assert!(verify_known(Vec::new(), &known).is_err());
        assert!(!known_keys(KEYS).is_empty());
    }
}
