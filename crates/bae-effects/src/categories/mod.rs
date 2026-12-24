//! Registration of the built-in effects by AE category.
use crate::{Builtin, Implementation, PLUGIN_ID, declarative_info, packed};
use bae_plugin::{Diagnostic, MemorySource, declarative::DeclarativeEffect};

/// One embedded declarative package ([`crate::packed`]).
struct Embedded {
    dir: &'static str,
    files: &'static [&'static str],
}

macro_rules! embedded {
    ($dir:literal, [$($file:literal),* $(,)?]) => {
        $crate::categories::Embedded {
            dir: $dir,
            files: &[$({
                // (There is such a file.)
                const _: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/packages/", $dir, "/", $file));
                $file
            }),*],
        }
    };
}

pub(super) mod audio;
pub(super) mod blur_sharpen;
pub(super) mod channel;
pub(super) mod channel_3d;
pub(super) mod color;
pub(super) mod controls;
pub(super) mod distort;
pub(super) mod generate;
pub(super) mod immersive;
pub(super) mod keying;
pub(super) mod layer_styles;
pub(super) mod matte;
pub(super) mod noise_grain;
pub(super) mod perspective;
pub(super) mod simulation;
pub(super) mod stylize;
pub(super) mod text;
pub(super) mod time;
pub(super) mod transition;
pub(super) mod utility;

impl Embedded {
    fn register(&self, out: &mut Vec<Builtin>) -> Result<(), Vec<Diagnostic>> {
        let text = |file| packed::text(&format!("{}/{file}", self.dir));
        let mut source = MemorySource::new(format!("builtin:{PLUGIN_ID}/{}", self.dir))
            .with_file("bae-plugin.toml", text("bae-plugin.toml"))
            .with_file(
                "shaders/channel_math.wgsl",
                bae_gpu::wgsl!("../shaders/channel_math.wgsl"),
            )
            .with_file(
                "shaders/blend.wgsl",
                bae_gpu::wgsl!("../shaders/generated_blend.wgsl"),
            );
        for file in self.files {
            source = source.with_file(*file, text(file));
        }
        let zh: toml::Table = toml::from_str(text("locales/zh-CN.toml")).map_err(|e| {
            vec![Diagnostic::error(
                format!("{}/locales/zh-CN.toml", self.dir),
                e.to_string(),
            )]
        })?;
        for fx in DeclarativeEffect::load_builtin(&source)? {
            let info = declarative_info(&fx, &zh);
            out.push(Builtin {
                info,
                implementation: Implementation::Declarative(fx),
                prepare: None,
                alias: None,
            });
        }
        Ok(())
    }
}

fn packages(registry: &mut crate::Registry, packages: &[Embedded]) {
    for pkg in packages {
        pkg.register(&mut registry.effects)
            .unwrap_or_else(|d| panic!("bae-effects: built-in packages are invalid: {d:?}"));
    }
}
