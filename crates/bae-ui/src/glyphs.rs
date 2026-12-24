//! The letters of the interface's own texts, drawn ahead while the user does nothing: egui draws
//! a letter when a text with it is first shown, which made the first menu, panel or dialog with
//! many new ones (Chinese has more than a thousand) take longer than the next.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Context, FontId};

use crate::i18n::{self, Lang};
use crate::theme;

/// What drawing ahead takes of the UI thread at a time.
const STEP: Duration = Duration::from_millis(2);
/// Between two of them, for whatever else there is to do.
const PAUSE: Duration = Duration::from_millis(10);
/// So long after the user did something, nothing is drawn ahead.
const QUIET: Duration = Duration::from_millis(500);

/// A letter to draw: with how much of a pixel left of it, in quarters. egui draws Latin ones for
/// each.
type Letter = (char, u8);

/// Draws the letters ahead.
#[derive(Default)]
pub struct Ahead {
    /// The language and the scale (as bits) of `rest`.
    of: Option<(Lang, u32)>,
    /// Those a thread is looking for in the texts.
    looking: Option<Receiver<Vec<Letter>>>,
    /// Those not drawn yet, the next one last.
    rest: Vec<(FontId, Letter)>,
    /// How much of egui's picture of the letters is used. Less than before: it is a new one.
    used: f32,
    not_before: Option<Instant>,
}

impl Ahead {
    /// The user did something: not now.
    pub fn wait(&mut self) {
        self.not_before = Some(Instant::now() + QUIET);
    }

    /// Draws some of the letters if it is time to. When to call it again; `None`: all are drawn.
    /// Only after a frame of `ctx`.
    pub fn step(&mut self, ctx: &Context) -> Option<Instant> {
        let start = Instant::now();
        let of = (i18n::lang(), ctx.pixels_per_point().to_bits());
        let used = ctx.fonts(|f| f.font_atlas_fill_ratio());
        if self.of != Some(of) || used < self.used {
            self.of = Some(of);
            self.rest.clear();
            self.looking = Some(look(of.0));
            // (The app may just have started: other things first.)
            self.wait();
        }
        self.used = used;
        if self.looking.is_none() && self.rest.is_empty() {
            return None;
        }
        if let Some(at) = self.not_before.filter(|at| *at > start) {
            return Some(at);
        }
        if let Some(looking) = &self.looking {
            let letters = match looking.try_recv() {
                Err(TryRecvError::Empty) => return Some(start + PAUSE),
                found => found.unwrap_or_default(),
            };
            self.looking = None;
            // (Most small texts are numbers and names, or there from the start.)
            let latin = letters.iter().filter(|(c, _)| c.is_ascii());
            let small = latin.map(|l| (theme::small(), *l));
            let body = letters.iter().rev().map(|l| (theme::body(), *l));
            self.rest = small.chain(body).collect();
        }
        let mut longest = Duration::ZERO;
        while let Some((font, letter)) = self.rest.pop() {
            let before = start.elapsed();
            draw(ctx, font, letter);
            longest = longest.max(start.elapsed() - before);
            if start.elapsed() + longest > STEP {
                break;
            }
        }
        self.used = ctx.fonts(|f| f.font_atlas_fill_ratio());
        if self.rest.is_empty() {
            // They go to the GPU now, not with the frame that shows them.
            ctx.request_repaint();
        }
        Some(Instant::now() + PAUSE)
    }
}

fn draw(ctx: &Context, font: FontId, (letter, quarters): Letter) {
    let space = f32::from(quarters) * 0.25 / ctx.pixels_per_point();
    let mut job = LayoutJob::default();
    let format = TextFormat::simple(font, Color32::PLACEHOLDER);
    job.append(letter.encode_utf8(&mut [0; 4]), space, format);
    ctx.fonts_mut(|f| f.layout_job(job));
}

/// Looks for the letters of the interface in `lang`, on a thread: there are thousands of texts.
fn look(lang: Lang) -> Receiver<Vec<Letter>> {
    let (found, looking) = channel();
    let look = move || drop(found.send(letters(lang)));
    // (No thread: they are drawn when they are shown.)
    let _ = std::thread::Builder::new()
        .name("bae-letters".into())
        .spawn(look);
    looking
}

/// Those most texts have first.
fn letters(lang: Lang) -> Vec<Letter> {
    let latin = ('!'..='~').flat_map(|c| (0..4).map(move |quarters| (c, quarters)));
    let mut letters: Vec<Letter> = latin.collect();
    if lang == Lang::Zh {
        let mut times: HashMap<char, usize> = HashMap::new();
        for (_, text) in i18n::all_pairs() {
            for c in text.chars().filter(|c| !c.is_ascii()) {
                *times.entry(c).or_default() += 1;
            }
        }
        let mut chinese: Vec<_> = times.into_iter().collect();
        chinese.sort_unstable_by_key(|&(c, times)| (std::cmp::Reverse(times), c));
        // (egui draws Chinese ones on whole pixels only, their commas are not among them.)
        let whole = |c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}');
        let quarters = |c| 0..if whole(c) { 1 } else { 4 };
        let of = |(c, _)| quarters(c).map(move |quarters| (c, quarters));
        letters.extend(chinese.into_iter().flat_map(of));
    }
    letters
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        let ctx = Context::default();
        theme::apply(&ctx);
        frame(&ctx, &[]);
        ctx
    }

    fn frame(ctx: &Context, texts: &[&str]) {
        let mut input = egui::RawInput {
            max_texture_side: Some(16384),
            ..Default::default()
        };
        let window = input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
        window.native_pixels_per_point = Some(2.0);
        let show = |ui: &mut egui::Ui| {
            for text in texts {
                let text = egui::RichText::new(*text).font(theme::body());
                ui.add(egui::Label::new(text).extend());
            }
        };
        ctx.run_ui(input, show).textures_delta.clear();
    }

    /// How many pixels of letters there are.
    fn drawn(ctx: &Context) -> usize {
        let image = ctx.fonts(|f| f.image());
        let any = |c: &&Color32| **c != Color32::TRANSPARENT;
        image.pixels.iter().filter(any).count()
    }

    /// All are drawn, in steps, none while the user does something; then the interface's texts
    /// need no others.
    #[test]
    fn the_interface_has_its_letters_before_it_shows_them() {
        let ctx = context();
        let mut ahead = Ahead::default();
        // (The language of the other tests stays.)
        let of = (i18n::lang(), ctx.pixels_per_point().to_bits());
        (ahead.of, ahead.looking) = (Some(of), Some(look(Lang::Zh)));
        let none = drawn(&ctx);
        ahead.wait();
        assert!(ahead.step(&ctx).unwrap() > Instant::now());
        assert_eq!(drawn(&ctx), none);

        ahead.not_before = None;
        let mut steps = 0;
        while ahead.step(&ctx).is_some() {
            steps += 1;
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(steps > 2, "{steps}");
        let all = drawn(&ctx);
        let texts: Vec<&str> = i18n::all_pairs().iter().map(|(_, zh)| *zh).collect();
        for texts in texts.chunks(200) {
            frame(&ctx, texts);
        }
        let more = drawn(&ctx) - all;
        // (Letters that change next to some others.)
        assert!(
            more * 50 < all - none,
            "{more} after {all}, {none} at first"
        );

        // Another scale needs others.
        ctx.set_pixels_per_point(1.0);
        frame(&ctx, &[]);
        assert!(ahead.step(&ctx).is_some());
    }
}
