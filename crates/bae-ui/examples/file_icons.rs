//! Isolated preview of the fallback icons, with no external artwork in the capture.
use bae_ui::file_icon::for_name;
use eframe::egui::{
    self, Align2, Color32, FontId, Id, Rect, TextureHandle, ViewportCommand, pos2, vec2,
};

struct Window(usize);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx();
        let p = ui.painter();
        let formats = [
            "PSD", "PSB", "AI", "EPS", "AEP", "AEPX", "PRPROJ", "BLEND", "DRP", "DRT", "C4D",
        ];
        for (row, side) in [(0, 16usize), (1, 32usize)] {
            let y = 44. + 78. * row as f32;
            let dark = row == 0;
            let bg = if dark { 43 } else { 216 };
            let ink = Color32::from_gray(255 - bg);
            p.rect_filled(
                Rect::from_min_size(pos2(0., y - 44.), vec2(760., 78.)),
                0.,
                Color32::from_gray(bg),
            );
            for (i, ext) in formats.into_iter().enumerate() {
                let x = 35. + i as f32 * 69.;
                ctx.data_mut(|d| {
                    d.insert_temp(Id::new(("file-icon", ext, side)), None::<TextureHandle>)
                });
                for s in [16usize, 32] {
                    ctx.data_mut(|d| {
                        d.insert_temp(Id::new(("file-icon", ext, s)), None::<TextureHandle>)
                    });
                }
                let rect = Rect::from_center_size(pos2(x, y - 11.), vec2(side as f32, side as f32));
                for_name(&format!("item.{ext}")).unwrap().paint(p, rect);
                p.text(
                    pos2(x, y + 17.),
                    Align2::CENTER_CENTER,
                    ext,
                    FontId::proportional(12.),
                    ink,
                );
            }
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let data: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            image::save_buffer(
                "fallback.png",
                &data,
                image.width() as u32,
                image.height() as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.0 += 1;
        if self.0 == 5 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    std::thread::spawn(|| {
        for size in [16, 32] {
            for ext in [
                "psd",
                "ai",
                "aep",
                "drp",
                "blend",
                "prproj",
                "baeunassigned",
            ] {
                if let Some(bitmap) = bae_platform::file_icon::lookup(ext, size) {
                    assert_eq!(bitmap.pixels.len(), size * size * 4);
                }
            }
        }
        assert!(bae_platform::file_icon::lookup("../bad", 32).is_none());
    })
    .join()
    .unwrap();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([760., 156.]),
        ..Default::default()
    };
    eframe::run_native(
        "File type icons",
        options,
        Box::new(|_| Ok(Box::new(Window(0)))),
    )
}
