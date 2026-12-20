//! Write a new binary project from an AE interchange file or a project imported into BAE.
use bae_interop_ae::{aep, export, open_project_into};
use bae_model::Project;
use std::{env, fs, path::PathBuf, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let input = PathBuf::from(args.next().ok_or("missing input")?);
    let output = PathBuf::from(args.next().ok_or("missing output")?);
    let mut project = Project::new();
    open_project_into(&input, &mut project.stage, &|_| None)?;
    let start = Instant::now();
    let doc = export::export(&project.stage, &export::ExportOptions::default());
    let bytes = aep::encode(&doc, &|_: &str| None)?;
    use std::io::Write;
    let mut file = fs::File::create_new(&output)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    println!("{} bytes in {:?}", bytes.len(), start.elapsed());
    if let Some(path) = args.next() {
        fs::File::create_new(path)?.write_all(doc.to_json(true).as_bytes())?;
    }
    if let Some(path) = args.next() {
        let path = PathBuf::from(path);
        if path.exists() {
            return Err("project already exists".into());
        }
        project.save_as(path)?;
    }
    Ok(())
}
