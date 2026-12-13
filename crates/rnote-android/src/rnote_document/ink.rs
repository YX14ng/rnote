//! The writing and the text of the document, for the ink index and the search.

use std::path::Path;

use parry2d_f64::bounding_volume::Aabb;
use parry2d_f64::math::Vector2;
use rnote_compose::ext::DAffine2Ext;
use rnote_compose::shapes::Shapeable;
use rnote_engine::strokes::{Stroke, TextStroke};
use serde_json::json;
use unicode_segmentation::GraphemeCursor;

use super::RnoteDocument;
use crate::ink_index::fragments::{self, InkStroke};
use crate::ink_index::search::{self, Hit, TypedText};
use crate::ink_index::store::{self, InkIndex};

// Only the JNI entry points, built for Android, call them outside of tests.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl RnoteDocument {
    /// The pen strokes, in the order they were drawn.
    pub(crate) fn ink_strokes(&self) -> Vec<InkStroke> {
        fragments::ink_strokes(&self.engine)
    }

    /// The fragments of the writing the index at `index_path` (in `language`) has no
    /// reading of, as JSON: `[{"hash", "rect": [4], "strokes": [[[x, y, t], ...], ...],
    /// "before", "previous"}]`, the last two as [`store::Pending`] has them (or null).
    /// Readings of fragments that are gone are dropped from the index.
    #[cfg(test)]
    pub(crate) fn ink_pending_json(
        &self,
        index_path: &Path,
        language: &str,
    ) -> anyhow::Result<String> {
        pending_json(&self.ink_strokes(), index_path, language)
    }

    /// Where `query` is in the writing read into the index at `index_path` and in the text
    /// boxes, in reading order, as JSON: `[{"rects": [[left, top, right, bottom], ...]}]`.
    #[cfg(test)]
    pub(crate) fn ink_search_json(&self, index_path: &Path, query: &str) -> anyhow::Result<String> {
        self.begin_ink_search().run_json(index_path, query)
    }

    /// Takes the writing and the text boxes for a search that runs apart from the document,
    /// see [`InkSearch::run_json`]; reading the writing into fragments is the slow part.
    pub(crate) fn begin_ink_search(&self) -> InkSearch {
        InkSearch { strokes: self.ink_strokes(), texts: self.text_strokes() }
    }

    /// The text boxes with their bounds.
    fn text_strokes(&self) -> Vec<(TextStroke, [f64; 4])> {
        let everything = Aabb::new(Vector2::splat(-1e9), Vector2::splat(1e9));
        self.engine
            .extract_content_in_bounds(everything)
            .strokes
            .iter()
            .filter_map(|layered| match layered.stroke.as_ref() {
                Stroke::TextStroke(text) => {
                    let b = layered.stroke.bounds();
                    Some((text.clone(), [b.mins.x, b.mins.y, b.maxs.x, b.maxs.y]))
                }
                _ => None,
            })
            .collect()
    }
}

/// The writing and the text boxes of a document as they were, to search on any thread.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) struct InkSearch {
    strokes: Vec<InkStroke>,
    texts: Vec<(TextStroke, [f64; 4])>,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl InkSearch {
    /// Where `query` is in the writing read into the index at `index_path` and in the text
    /// boxes, in reading order, as JSON: `[{"rects": [[left, top, right, bottom], ...]}]`.
    pub(crate) fn run_json(&self, index_path: &Path, query: &str) -> anyhow::Result<String> {
        let current = fragments::fragments(&self.strokes);
        let index = InkIndex::stored(index_path).unwrap_or_else(|| InkIndex::empty(""));
        let typed: Vec<TypedText> = self
            .texts
            .iter()
            .map(|(text, bounds)| TypedText { text: text.text.clone(), bounds: *bounds })
            .collect();
        let list: Vec<_> = search::search(&index, &current, &typed, query)
            .into_iter()
            .map(|hit| {
                let rects = match hit {
                    Hit::Ink { rects } => rects,
                    Hit::Typed { text, range, bounds } => {
                        typed_rects(&self.texts[text].0, range).unwrap_or_else(|| vec![bounds])
                    }
                };
                json!({ "rects": rects })
            })
            .collect();
        Ok(serde_json::to_string(&list)?)
    }
}

fn hundredths(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Where the bytes `range` of `text` are on the page, a rectangle per line they cover.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn typed_rects(text: &TextStroke, range: std::ops::Range<usize>) -> Option<Vec<[f64; 4]>> {
    let len = text.text.len();
    let start = GraphemeCursor::new(range.start, len, true);
    let end = GraphemeCursor::new(range.end, len, true);
    let rects =
        text.text_style.get_selection_rects_for_cursors(text.text.clone(), &start, &end).ok()?;
    let affine = text.affine.to_kurbo();
    let rects: Vec<[f64; 4]> = rects
        .into_iter()
        .map(|rect| {
            let r = affine.transform_rect_bbox(rect);
            [r.x0, r.y0, r.x1, r.y1]
        })
        .collect();
    (!rects.is_empty()).then_some(rects)
}

/// What [`RnoteDocument::ink_pending_json`] gives, from the pen `strokes` taken out of the
/// document: the work after that needs no document, so it can run off the document's thread.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn pending_json(
    strokes: &[InkStroke],
    index_path: &Path,
    language: &str,
) -> anyhow::Result<String> {
    let current = fragments::fragments(strokes);
    let todo = store::with_index(index_path, language, |index| store::pending(index, &current))?;
    let list: Vec<_> = todo
        .iter()
        .map(|store::Pending { fragment, before, previous }| {
            let strokes: Vec<Vec<[f64; 3]>> = fragment
                .strokes
                .iter()
                // A hundredth is finer than the recognizer needs, and keeps the JSON small.
                .map(|stroke| {
                    stroke
                        .iter()
                        .map(|&(x, y, t)| [hundredths(x), hundredths(y), t as f64])
                        .collect()
                })
                .collect();
            json!({
                "hash": fragment.hash,
                "rect": fragment.rect,
                "strokes": strokes,
                "before": before,
                "previous": previous,
            })
        })
        .collect();
    Ok(serde_json::to_string(&list)?)
}
