//! Edit ▸ Find and Replace, Type ▸ Find/Replace Font and Smart Punctuation.

use bae_model::{TextDocument, TextReplacement};
use serde::Deserialize;

use super::*;
use crate::find::{self, Marks, Wanted};

/// What was changed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ReplacedOutput {
    /// The texts.
    pub paths: Vec<PrimPath>,
    /// How many places in these.
    pub count: usize,
}

/// Has each of `texts` be what `new` makes of it, and how many places that changed.
fn change(
    tx: &mut Transaction<'_>,
    texts: Vec<PrimPath>,
    new: impl Fn(&TextDocument) -> (usize, TextDocument),
) -> Result<ReplacedOutput, CommandError> {
    let mut out = ReplacedOutput {
        paths: Vec::new(),
        count: 0,
    };
    for art in texts {
        let Some(was) = find::document(tx.stage(), &art) else {
            continue;
        };
        let (count, now) = new(&was);
        if now == was {
            continue;
        }
        let now = Value::TextDocument(Box::new(now));
        set(tx, &art, "text:source", now)?;
        out.count += count;
        out.paths.push(art);
    }
    Ok(out)
}

/// The texts of `objects`, each once.
fn texts_of(stage: &Stage, objects: &[PrimPath]) -> Result<Vec<PrimPath>, CommandError> {
    let mut out: Vec<PrimPath> = Vec::new();
    for object in objects {
        require_art(stage, object)?;
        for text in find::texts(stage, object, false, false) {
            if !out.contains(&text) {
                out.push(text);
            }
        }
    }
    Ok(out)
}

pub struct ReplaceText;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceTextParams {
    /// A drawing, or a layer, group or symbol of one.
    pub within: PrimPath,
    /// What is looked for.
    pub find: String,
    /// What takes its place, with the style of its first letter.
    #[serde(default)]
    pub replace: String,
    /// Large and small letters are different.
    #[serde(default)]
    pub case: bool,
    /// Only where it is no part of a longer word.
    #[serde(default)]
    pub whole: bool,
    /// Also in what is hidden.
    #[serde(default)]
    pub hidden: bool,
    /// Also in what is locked.
    #[serde(default)]
    pub locked: bool,
}

impl Command for ReplaceText {
    type Params = ReplaceTextParams;
    type Output = ReplacedOutput;
    const ID: &'static str = "art.replace_text";
    const TITLE: &'static str = "Find and Replace";
    const DESCRIPTION: &'static str = "Replace letters in all texts of a drawing, or of a layer, group or symbol. Hidden and locked texts stay as they are unless asked for. Returns the texts that changed and how many places.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ReplacedOutput, CommandError> {
        if p.find.is_empty() {
            return Err(fail("nothing to look for".to_owned()));
        }
        tx.stage().require_prim(&p.within)?;
        let texts = find::texts(tx.stage(), &p.within, p.hidden, p.locked);
        let (find, case, whole) = (p.find, p.case, p.whole);
        let wanted = Wanted { find, case, whole };
        change(tx, texts, |was| {
            let all = find::matches(&was.text, &wanted).into_iter();
            let text = &p.replace;
            let all: Vec<_> = all
                .map(|range| TextReplacement {
                    range,
                    text: text.clone(),
                })
                .collect();
            (all.len(), find::with(was, &all))
        })
    }
}

pub struct ReplaceFont;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceFontParams {
    /// Texts; of groups and layers all texts in them that are neither hidden nor locked.
    pub objects: Vec<PrimPath>,
    /// PostScript name of the font whose letters are changed.
    pub from: String,
    /// And of the one they get.
    pub to: String,
}

impl Command for ReplaceFont {
    type Params = ReplaceFontParams;
    type Output = ReplacedOutput;
    const ID: &'static str = "art.replace_font";
    const TITLE: &'static str = "Replace Font";
    const DESCRIPTION: &'static str = "Give the letters that have a font another one, in texts of a drawing or in all texts of its groups and layers. Returns the texts that changed and how many places.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ReplacedOutput, CommandError> {
        if p.to.is_empty() {
            return Err(fail("a font has a name".to_owned()));
        }
        let texts = texts_of(tx.stage(), &p.objects)?;
        change(tx, texts, |was| {
            let all = find::with_font(was, &p.from);
            let mut now = was.clone();
            // (An empty text has the font all the same: for what is typed.)
            if was.text.is_empty() && was.style.font == p.from {
                now.style.font.clone_from(&p.to);
            }
            for range in &all {
                now.edit_styles(range.clone(), |s| s.font.clone_from(&p.to));
            }
            (all.len(), now)
        })
    }
}

pub struct SmartPunctuation;

#[derive(Deserialize, JsonSchema)]
pub struct SmartPunctuationParams {
    /// Texts; of groups and layers all texts in them that are neither hidden nor locked.
    pub objects: Vec<PrimPath>,
    /// `ff`, `fi` and `ffi` become one letter.
    #[serde(default)]
    pub ligature_ff: bool,
    /// `ff`, `fl` and `ffl` become one letter.
    #[serde(default)]
    pub ligature_fl: bool,
    /// Straight quotes and apostrophes become those of a typesetter.
    #[serde(default)]
    pub quotes: bool,
    /// Several spaces after a period become one.
    #[serde(default)]
    pub spaces: bool,
    /// Two hyphens become an en dash, three an em dash.
    #[serde(default)]
    pub dashes: bool,
    /// Three periods become one mark.
    #[serde(default)]
    pub ellipses: bool,
    /// `1/2` and others there is a letter for become that.
    #[serde(default)]
    pub fractions: bool,
}

impl SmartPunctuationParams {
    pub fn marks(&self) -> Marks {
        Marks {
            ligature_ff: self.ligature_ff,
            ligature_fl: self.ligature_fl,
            quotes: self.quotes,
            spaces: self.spaces,
            dashes: self.dashes,
            ellipses: self.ellipses,
            fractions: self.fractions,
        }
    }
}

impl Command for SmartPunctuation {
    type Params = SmartPunctuationParams;
    type Output = ReplacedOutput;
    const ID: &'static str = "art.smart_punctuation";
    const TITLE: &'static str = "Smart Punctuation";
    const DESCRIPTION: &'static str = "Put a typesetter's marks in the place of a typewriter's in texts of a drawing: quotes, dashes, ellipses, ligatures, fractions, one space after a period. Returns the texts that changed and how many places.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ReplacedOutput, CommandError> {
        let texts = texts_of(tx.stage(), &p.objects)?;
        let wanted = p.marks();
        change(tx, texts, |was| {
            let all = find::marks(&was.text, wanted);
            (all.len(), find::with(was, &all))
        })
    }
}
