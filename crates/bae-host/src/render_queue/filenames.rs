//! File Name and Location Templates for a single Output Module.

use chrono::{Datelike, Local, Timelike};

use super::*;

pub const SIMPLE: &str = "[compName].[extension]";
/// AE 26's File Name and Location templates in its menu order.
pub const PRESETS: &[(&str, &str)] = &[
    ("Comp Name", SIMPLE),
    ("Comp Folder and Name", "[compName]/[compName].[extension]"),
    (
        "Comp and Output Module Name",
        "[compName]_[outputModule].[extension]",
    ),
    (
        "Project and Comp Name",
        "[projectName]_[compName].[extension]",
    ),
    (
        "Comp Name and Dimensions",
        "[compName]_[width]x[height].[extension]",
    ),
    (
        "Comp and Frame Range",
        "[compName]_[startFrame]-[endFrame].[extension]",
    ),
    (
        "Comp Name and Date/Time",
        "[compName]_[year]-[month]-[day]_[hour]-[minute]-[second].[extension]",
    ),
    (
        "Comp Name and Aspect Ratio",
        "[compName]_[aspectRatio].[extension]",
    ),
    (
        "Render Next to Project File",
        "[projectFolder]/[compName].[extension]",
    ),
];

pub const PROPERTIES: &[&str] = &[
    "compName",
    "projectName",
    "projectFolder",
    "outputModule",
    "extension",
    "width",
    "height",
    "aspectRatio",
    "startFrame",
    "endFrame",
    "year",
    "month",
    "day",
    "hour",
    "minute",
    "second",
    "####",
];

pub struct Context<'a> {
    pub comp: &'a CompInfo,
    pub start: i64,
    pub end: i64,
    pub project: Option<&'a Path>,
}

#[derive(Debug, Default, Clone)]
pub struct Naming {
    pub base: Option<PathBuf>,
    pub pattern: Option<String>,
}

impl Naming {
    pub fn in_comp_folder(base: &Path) -> Self {
        Self {
            base: Some(base.to_owned()),
            pattern: Some("[compName]/[compName].[extension]".into()),
        }
    }
}

impl Context<'_> {
    pub fn path(&self, module: &QueueOutput, pattern: &str) -> Option<PathBuf> {
        if pattern.trim().is_empty() {
            return None;
        }
        let mut result = String::new();
        let mut rest = pattern;
        let mut clock = None;
        while let Some(i) = rest.find('[') {
            result.push_str(&rest[..i]);
            let (key, tail) = rest[i + 1..].split_once(']')?;
            let part = match key {
                "compName" => sanitize(&self.comp.name),
                "projectName" => sanitize(
                    self.project
                        .and_then(Path::file_stem)
                        .and_then(|s| s.to_str())
                        .unwrap_or(tr("Untitled Project")),
                ),
                "projectFolder" if i == 0 && result.is_empty() => {
                    self.project?.parent()?.to_string_lossy().into_owned()
                }
                "outputModule" => sanitize(module.template.as_deref().unwrap_or_else(|| {
                    tr(om_template(module).unwrap_or_else(|| format_label(module.format)))
                })),
                "extension" => module.format.extension().to_owned(),
                "width" => self.comp.width.to_string(),
                "height" => self.comp.height.to_string(),
                "aspectRatio" => {
                    let (mut a, mut b) = (self.comp.width, self.comp.height);
                    while b != 0 {
                        (a, b) = (b, a % b);
                    }
                    format!(
                        "{}x{}",
                        self.comp.width / a.max(1),
                        self.comp.height / a.max(1)
                    )
                }
                "startFrame" => self.start.to_string(),
                "endFrame" => self.end.to_string(),
                "year" | "month" | "day" | "hour" | "minute" | "second" => {
                    let now = clock.get_or_insert_with(Local::now);
                    match key {
                        "year" => now.year().to_string(),
                        "month" => format!("{:02}", now.month()),
                        "day" => format!("{:02}", now.day()),
                        "hour" => format!("{:02}", now.hour()),
                        "minute" => format!("{:02}", now.minute()),
                        _ => format!("{:02}", now.second()),
                    }
                }
                n if !n.is_empty() && n.bytes().all(|c| c == b'#') => {
                    if module.format.is_image() {
                        format!("[{n}]")
                    } else {
                        String::new()
                    }
                }
                _ => return None,
            };
            result.push_str(&part);
            rest = tail;
        }
        result.push_str(rest);
        if result.ends_with(['/', '\u{5c}']) || result.contains('\0') {
            return None;
        }
        let path = PathBuf::from(result);
        let mut stem = path.file_stem()?.to_string_lossy().into_owned();
        if module.format.is_image() && !stem.contains('#') {
            stem.push_str("_[####]");
        }
        let path = path.with_file_name(format!("{stem}.{}", module.format.extension()));
        let base = module
            .naming
            .base
            .as_deref()
            .or_else(|| Path::new(&module.output).parent())
            .unwrap_or_else(|| Path::new(""));
        Some(base.join(path))
    }
    pub fn apply(&self, module: &mut QueueOutput, pattern: &str) -> bool {
        let Some(path) = self.path(module, pattern) else {
            return false;
        };
        if module.naming.base.is_none() {
            module.naming.base = Path::new(&module.output).parent().map(Path::to_owned);
        }
        module.output = path.to_string_lossy().into_owned();
        module.naming.pattern = Some(pattern.to_owned());
        true
    }
}
