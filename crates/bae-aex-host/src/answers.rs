//! What a plug-in said its picture of a frame will cover ([`crate::ipc::Runner::bounds`]),
//! kept on BAE's side.
//!
//! Planning a frame asks that of the frames that come next as well, each of them once more
//! with every frame before it: with eight frames ahead some twenty questions a frame, each
//! a round trip to the plug-in's process and two calls of the plug-in. The same question
//! has the same answer until that frame is drawn (the runner's own rule), so it is asked
//! once.

use std::collections::VecDeque;

use crate::ipc::{Frame, FrameContext, FrameTime, PreRendered};
use crate::layers::CompList;
use crate::params::ParamValue;

/// Answers kept: a few to each of the frames that may be rendered ahead.
const MOST: usize = 48;

/// All that is asked with.
#[derive(Clone, Copy)]
pub(crate) struct Question<'a> {
    pub instance: u64,
    pub at: FrameTime,
    pub values: &'a [ParamValue],
    pub frame: Frame,
    pub comp: &'a CompList,
    pub context: &'a FrameContext,
}

struct Answer {
    instance: u64,
    at: FrameTime,
    values: Vec<ParamValue>,
    frame: Frame,
    comp: CompList,
    context: FrameContext,
    said: PreRendered,
}

/// The newest last.
#[derive(Default)]
pub(crate) struct Answers(VecDeque<Answer>);

impl Answers {
    /// What was said to the same question.
    pub fn to(&self, q: &Question<'_>) -> Option<PreRendered> {
        let same = |a: &&Answer| {
            (a.instance, a.at, a.frame) == (q.instance, q.at, q.frame)
                && a.values == q.values
                && a.context == *q.context
                && a.comp == *q.comp
        };
        self.0.iter().rev().find(same).map(|a| a.said.clone())
    }

    pub fn keep(&mut self, q: &Question<'_>, said: &PreRendered) {
        if self.0.len() == MOST {
            self.0.pop_front();
        }
        self.0.push_back(Answer {
            instance: q.instance,
            at: q.at,
            values: q.values.to_vec(),
            frame: q.frame,
            comp: q.comp.clone(),
            context: q.context.clone(),
            said: said.clone(),
        });
    }

    /// The frame of `instance` at `at` is drawn: the plug-in may say something else of it
    /// after (it asked for a layer it did not get, say).
    pub fn drawn(&mut self, instance: u64, at: FrameTime) {
        self.0.retain(|a| (a.instance, a.at) != (instance, at));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::{Depth, IDENTITY, LayerInfo, LayerKind, Rect};

    fn frame(width: u32) -> Frame {
        Frame {
            width,
            height: 2,
            depth: Depth::Eight,
            scale: 1.0,
            origin: [0, 0],
            output: Rect::default(),
            asked: None,
            layer: LayerInfo {
                start: 0.0,
                in_point: 0.0,
                out_point: 1.0,
                stretch: 1.0,
                draft: false,
                pixel_aspect: 1.0,
                duration: 1.0,
                adjustment: false,
                three_d: false,
                solid: false,
                bounds: [0.0, 0.0, 4.0, 2.0],
                comp_background: [0.0; 3],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
        }
    }

    /// The same question has its answer until its frame is drawn; another value, size,
    /// time or mask is another question.
    #[test]
    fn the_same_question_is_asked_once() {
        let at = |time| FrameTime {
            time,
            step: 1,
            scale: 30,
        };
        let (one, two) = ([ParamValue::Int(1)], [ParamValue::Int(2)]);
        // However many layers there are.
        let list = |count| {
            let layers = (1..=count).map(crate::ipc::layer_of);
            CompList::new(layers.collect(), 0.1)
        };
        let (layers, more) = (list(100), list(101));
        let context = FrameContext::default();
        let masked = FrameContext {
            shutter: Some([180.0, 0.0]),
            ..FrameContext::default()
        };
        let q = Question {
            instance: 7,
            at: at(3),
            values: &one,
            frame: frame(4),
            comp: &layers,
            context: &context,
        };
        let said = |right| PreRendered {
            bounds: Rect::sized(right, 2),
            times: Vec::new(),
            input: None,
            renders: Vec::new(),
            values_at: Vec::new(),
            moments_at: Vec::new(),
            varies: None,
            mixed: None,
            whole: false,
        };
        let mut answers = Answers::default();
        assert_eq!(answers.to(&q), None);
        answers.keep(&q, &said(9));
        assert_eq!(answers.to(&q), Some(said(9)));
        let others = [
            Question { instance: 8, ..q },
            Question { at: at(4), ..q },
            Question { values: &two, ..q },
            Question {
                frame: frame(5),
                ..q
            },
            Question {
                context: &masked,
                ..q
            },
            Question { comp: &more, ..q },
        ];
        assert!(others.iter().all(|other| answers.to(other).is_none()));
        // Another frame drawn changes nothing, its own does.
        answers.keep(&others[1], &said(10));
        answers.drawn(7, at(4));
        assert_eq!(answers.to(&q), Some(said(9)));
        assert_eq!(answers.to(&others[1]), None);
        answers.drawn(7, at(3));
        assert_eq!(answers.to(&q), None);
        // The oldest make room.
        for time in 0..=MOST as u32 {
            let q = Question {
                at: at(time as i32),
                ..q
            };
            answers.keep(&q, &said(time));
        }
        assert_eq!(answers.to(&Question { at: at(0), ..q }), None);
        assert_eq!(answers.to(&Question { at: at(1), ..q }), Some(said(1)));
    }
}
