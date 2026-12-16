// Copyright 2021 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text shaping implementation using `harfrust`for shaping
//! and `icu` for text analysis.

use alloc::vec::Vec;
use parley_engine::shape::{CharCluster, Coverage};
use parley_engine::{Analysis, FontInstance, FontInstanceRef, ShapeOptions, Shaper};
use smallvec::SmallVec;

use super::layout::Layout;
use super::resolve::{ResolveContext, ResolvedStyle};
use super::style::{Brush, FontFeature};
use crate::FloatedBox;
use crate::util::{nearly_eq, nearly_zero};
use crate::{FontContext, FontData, Spacing};

use fontique::{self, Query, QueryFamily, QueryFont};
use parlance::{GenericFamily, Tag};

/// If these font features are passed to the shaper, optional ligatures are not applied.
///
/// Required ligation such as is common in cursive scripts' fonts is still applied.
///
/// Following [CSS Text 3 § 7.2][css-letter-spacing], pass these features if you are going to apply
/// something like `letter-spacing`. Unfortunately, that specification doesn't say which font
/// features specifically should be disabled. Here, we disable the OpenType features for "common",
/// "discretionary" and "historic" ligatures as given by [CSS Fonts 4 § 6.4][css-fonts-ligatures].
///
/// As of writing, this list matches Gecko. Blink additionally disables contextual alternates
/// (`calt`), but that's perhaps not desirable: disabling contextual alternates potentially makes
/// text render wrong.
///
/// [css-letter-spacing]: https://www.w3.org/TR/css-text-3/#letter-spacing-property
/// [css-fonts-ligatures]: https://www.w3.org/TR/css-fonts-4/#font-variant-ligatures-prop
const OPTIONAL_LIGATURES_OFF: [FontFeature; 4] = [
    FontFeature::new(Tag::new(b"liga"), 0),
    FontFeature::new(Tag::new(b"clig"), 0),
    FontFeature::new(Tag::new(b"dlig"), 0),
    FontFeature::new(Tag::new(b"hlig"), 0),
];

pub(crate) fn shape_text<'a, B: Brush>(
    rcx: &'a ResolveContext,
    fcx: &'a mut FontContext,
    styles: &'a [ResolvedStyle<B>],
    floated_boxes: &[FloatedBox],
    shaping_splits: &[usize],
    analysis: &Analysis,
    char_style_indices: &[u16],
    scx: &mut Shaper,
    text: &str,
    layout: &mut Layout<B>,
    style_features: &'a mut Vec<SmallVec<[FontFeature; 8]>>,
) {
    let scale = layout.data.scale;
    let line_breaking = layout.data.line_breaking;

    // Do nothing if there is no text or styles (there should always be a default style)
    if text.is_empty() || styles.is_empty() {
        return;
    }

    // WAFTMAIL: which styles have the system UI font as their primary family (see
    // `ShapeOptions::ui_cascade`).
    let ui_families: Vec<fontique::FamilyId> = fcx
        .collection
        .generic_families(GenericFamily::SystemUi)
        .collect();
    let style_ui: Vec<bool> = styles
        .iter()
        .map(|style| {
            rcx.stack(style.font_family)
                .and_then(|stack| stack.first())
                .is_some_and(|id| ui_families.contains(id))
        })
        .collect();
    let style_ui = &*style_ui;

    let mut fq = fcx.collection.query(&mut fcx.source_cache);

    let mut floated_box_iter = floated_boxes.iter().peekable();

    // Merge font features with letter-spacing ligature suppression.
    //
    // TODO: Do not suppress optional ligatures for cursive scripts - see
    // <https://www.w3.org/TR/css-text-4/#cursive-tracking>. This should be done after
    // <https://github.com/linebender/parley/pull/998> or equivalent.
    //
    // TODO: This copy is slightly unfortunate (though solvable). It's required currently,
    // because the iterator providing `ShapeOptions` has to provide a borrowed `&'a [FontFeature]`,
    // which cannot be tied to the lifetime of the call to `Iterator::next`. What we'd need is a
    // lending iterator (i.e., we probably just need to let `parley_engine` take some trait
    // providing the items).
    style_features.clear();
    style_features.extend(styles.iter().map(|style| {
        let style_features = rcx.features(style.font_features).unwrap_or(&[]);
        if !nearly_zero(style.letter_spacing) {
            // Later values override earlier values.
            OPTIONAL_LIGATURES_OFF
                .into_iter()
                .chain(style_features.iter().copied())
                .collect()
        } else {
            style_features.iter().copied().collect()
        }
    }));
    let style_features = &*style_features;

    // Split when shaping-relevant style properties change and at floated boxes.
    let items = {
        // TODO: we currently walk characters here, but we could instead just walk boundaries of
        // styles, explicit splits, and floated boxes.
        let char_count = char_style_indices.len();

        // The first character of the item currently being built.
        let mut item_start_char = 0_usize;

        let mut shaping_splits = shaping_splits.iter().copied().peekable();

        // Positioned at `item_start_char`, i.e., the first character not yet covered by an item.
        let mut chars = text.char_indices().enumerate().peekable();
        core::iter::from_fn(move || {
            if item_start_char == char_count {
                return None;
            }

            let item_style_index = char_style_indices[item_start_char];
            let item_style = &styles[usize::from(item_style_index)];

            // Items are at least one character long, therefore the item's own first character is
            // never a split point.
            let (_, (_, mut previous)) = chars.next()?;
            let legacy_ui = line_breaking == parley_engine::LineBreaking::WebKit26
                && style_ui[usize::from(item_style_index)];

            let char_end = loop {
                let Some(&(char_index, (byte_index, current))) = chars.peek() else {
                    // End of text.
                    break char_count;
                };

                // Split at floated boxes, so each box falls on a shaping boundary.
                //
                // We loop because there may be multiple boxes at this index.
                let mut split = false;
                while let Some(floated_box) = floated_box_iter.peek() {
                    if floated_box.index < byte_index {
                        // Floated boxes *before* this index are popped (this occurs if the itemizer
                        // split a run and we were not called, such as at a bidi boundary).
                        floated_box_iter.next();
                    } else if floated_box.index == byte_index {
                        floated_box_iter.next();
                        split = true;
                    } else {
                        break;
                    }
                }

                split |= shaping_splits.next_if_eq(&byte_index).is_some();

                // WAFTMAIL: WebKit 21624 measures a closing double quote and the
                // following Latin word separately in the system UI font (both en
                // and zh-CN). Suppress the cross-boundary pair adjustment only.
                // This does not introduce a wrap opportunity or disturb the
                // opening quote's kerning. The newer engine kerns both pairs.
                split |= legacy_ui && previous == '”' && current.is_ascii_alphabetic();
                previous = current;

                if split {
                    break char_index;
                }

                let style_index = char_style_indices[char_index];
                if style_index != item_style_index {
                    let style = &styles[usize::from(style_index)];
                    split = !nearly_eq(style.font_size, item_style.font_size)
                        || style.locale != item_style.locale
                        || style.font_variations != item_style.font_variations
                        || style.font_features != item_style.font_features
                        || !nearly_eq(style.letter_spacing, item_style.letter_spacing)
                        || !nearly_eq(style.word_spacing, item_style.word_spacing)
                        || style_ui[usize::from(style_index)]
                            != style_ui[usize::from(item_style_index)];
                }

                if split {
                    break char_index;
                }

                chars.next();
            };

            item_start_char = char_end;
            Some(parley_engine::itemize::Item {
                char_end: char_end as u32,
                options: ShapeOptions {
                    language: item_style.locale,
                    font_size: item_style.font_size,
                    // TODO: Keep the logical font size in `ResolvedStyle` instead of
                    // dividing the scale back out.
                    point_size: item_style.font_size / scale,
                    features: &style_features[item_style_index as usize],
                    variations: rcx.variations(item_style.font_variations).unwrap_or(&[]),
                    ui_cascade: style_ui[usize::from(item_style_index)],
                },
            })
        })
    };

    let font_selector = FontSelector::new(&mut fq, rcx, styles, &ui_families);

    scx.shape_text(
        text,
        analysis,
        char_style_indices,
        items,
        font_selector,
        false,
        &mut layout.data.shaped_text,
    );

    for shaped_run_idx in 0..layout.data.shaped_text.runs().len() {
        let shaped_run = &layout.data.shaped_text.runs()[shaped_run_idx];
        let run_style_index = char_style_indices[shaped_run.range.char_range.start];
        let run_style = &styles[usize::from(run_style_index)];

        layout.data.process_shaped_run(
            shaped_run_idx,
            // TODO: should we get the *item's* style here?
            //
            // Using the run's style for word and letter spacing is probably correct (and in fact,
            // we probably shouldn't itemize on them; we should just ensure we don't ligate if
            // they're non-zero).
            run_style,
            Spacing::new(
                run_style.word_spacing,
                run_style.letter_spacing,
                shaped_run.script,
            ),
            char_style_indices,
        );
    }
}

/// The font to use if a font query doesn't return any font candidates at all.
#[derive(Debug)]
enum LastResortFont {
    Unresolved,
    Resolved(FontInstance),
    Unavailable,
}

struct FontSelector<'a, 'b, B: Brush> {
    query: &'b mut Query<'a>,
    fonts_id: Option<usize>,
    rcx: &'a ResolveContext,
    styles: &'a [ResolvedStyle<B>],
    style_index: u16,
    attrs: fontique::Attributes,

    /// Whether [`Self::query`] yields any font, cached.
    query_yields_font: Option<bool>,

    /// The font to use if [`Self::query`] doesn't return any font.
    last_resort_font: LastResortFont,

    /// WAFTMAIL: the current segment's script and language, for the platform cascade.
    segment_script: Option<fontique::Script>,
    segment_locale: Option<alloc::string::String>,
    /// WAFTMAIL: the platform cascade families inserted into the style's families: after the
    /// system UI family, and after all of them (see `select_font`).
    cascade: (Option<fontique::FamilyId>, Option<fontique::FamilyId>),
    /// WAFTMAIL: the families of the system UI font.
    ui_families: &'b [fontique::FamilyId],
    /// WAFTMAIL: the font picked for the current cluster (owned, so that a fallback query
    /// can run before it is returned).
    selected: Option<QueryFont>,
    /// WAFTMAIL: the weight of the style's primary font, which the platform picks a fallback
    /// font's instance by (see `FontInstance::instance_weight`).
    primary_weight: Option<f32>,
    /// WAFTMAIL: the metrics font of the current cluster (see `FontInstance::metrics_font`).
    selected_metrics: Option<FontData>,
    /// WAFTMAIL: the current cluster's font keeps its own coordinates (see
    /// `FontInstance::own_variations`).
    selected_own_variations: bool,
    /// WAFTMAIL: whether the query's families were set for a cluster of script-neutral
    /// characters, which don't take the segment's script cascade family (see `select_font`).
    neutral: bool,
}

impl<'a, 'b, B: Brush> FontSelector<'a, 'b, B> {
    /// Construct a new `FontSelector`.
    ///
    /// If `query` ends up not returning a font for a query, the `last_resort_font` is returned
    /// instead.
    fn new(
        query: &'b mut Query<'a>,
        rcx: &'a ResolveContext,
        styles: &'a [ResolvedStyle<B>],
        ui_families: &'b [fontique::FamilyId],
    ) -> Self {
        let attrs = fontique::Attributes::default();

        Self {
            query,
            fonts_id: None,
            rcx,
            styles,
            style_index: 0,
            attrs,
            query_yields_font: None,
            last_resort_font: LastResortFont::Unresolved,
            segment_script: None,
            segment_locale: None,
            cascade: (None, None),
            ui_families,
            selected: None,
            selected_metrics: None,
            selected_own_variations: false,
            primary_weight: None,
            neutral: false,
        }
    }
}

impl<'a, 'b, B: Brush> parley_engine::FontSelector for FontSelector<'a, 'b, B> {
    fn begin_segment(
        &mut self,
        segment: &parley_engine::itemize::Segment,
        options: &ShapeOptions<'_>,
    ) {
        self.query.set_fallbacks(fontique::FallbackKey::new(
            segment.script,
            options.language.as_ref(),
        ));
        self.query_yields_font = None;
        let script: fontique::Script = segment.script.into();
        let locale = options.language.as_ref().map(|l| l.as_str().into());
        if self.segment_script != Some(script) || self.segment_locale != locale {
            // The cascade family depends on the script: pick it again for this segment.
            self.fonts_id = None;
        }
        self.segment_script = Some(script);
        self.segment_locale = locale;
    }

    fn select_font(
        &mut self,
        _segment: &parley_engine::itemize::Segment,
        _options: &ShapeOptions<'_>,
        cluster: &mut CharCluster,
    ) -> Option<FontInstanceRef<'_>> {
        let style_index = cluster.style_index();
        let is_emoji = cluster.is_emoji();
        // WAFTMAIL: punctuation and symbols (script Common or Inherited) in a CJK segment
        // don't take the segment's script cascade family: WebKit falls back per character, so
        // 」 after Hangul takes the font the platform gives 」 (full width), not Apple SD
        // Gothic Neo's narrow one. Characters of the script itself still take it.
        let neutral = cluster_is_script_neutral(cluster);
        if neutral != self.neutral {
            self.neutral = neutral;
            self.fonts_id = None;
        }
        // WAFTMAIL: the cluster's first letter of the segment's script, for the script's
        // cascade family (see `cascade_family`).
        let script_char = (!neutral)
            .then(|| {
                cluster
                    .chars()
                    .iter()
                    .find(|c| c.contributes_to_shaping && !c.is_control_character)
                    .map(|c| c.ch)
            })
            .flatten();

        if style_index != self.style_index || is_emoji || self.fonts_id.is_none() {
            self.style_index = style_index;
            let style = &self.styles[style_index as usize];

            let fonts_id = style.font_family.id();
            let stack = self.rcx.stack(style.font_family).unwrap_or(&[]);
            // WAFTMAIL: put the family the platform's cascade list gives this script after the
            // style's own families, ahead of the generic fallbacks, as WebKit does on macOS
            // (CJK in a serif stack falls back to Songti, in a sans stack to PingFang, in the
            // system UI font to its PingFang UI variant).
            let cascade = cascade_family(
                self.query,
                stack.first().copied(),
                self.segment_script,
                script_char,
                self.segment_locale.as_deref(),
            );
            // WAFTMAIL: WebKit expands `system-ui` (and `-apple-system`) into the system font
            // followed by its cascade list (`FontCascadeDescription::effectiveFamilyAt`), so in
            // `-apple-system, "PingFang SC"` CJK takes the hidden PingFang UI variant the
            // system font cascades to, ahead of the named family that follows.
            let ui_index = stack.iter().position(|id| self.ui_families.contains(id));
            let ui_cascade = match ui_index {
                Some(0) => cascade,
                Some(index) => cascade_family(
                    self.query,
                    Some(stack[index]),
                    self.segment_script,
                    script_char,
                    self.segment_locale.as_deref(),
                ),
                None => None,
            };
            if (ui_cascade, cascade) != self.cascade {
                self.cascade = (ui_cascade, cascade);
                self.fonts_id = None;
            }
            let split = ui_index.map_or(stack.len(), |index| index + 1);
            // WAFTMAIL: the system UI font cascades emoji to its hidden variant of Apple Color
            // Emoji (".Apple Color Emoji UI", with wider tracking), which WebKit takes for emoji
            // after `system-ui` in the stack; other stacks fall back to Apple Color Emoji.
            let ui_emoji = if is_emoji {
                ui_index.and_then(|index| {
                    self.query.cascade_family(
                        Some(stack[index]),
                        "\u{1F600}",
                        self.segment_locale.as_deref(),
                    )
                })
            } else {
                None
            };
            let fonts = stack[..split]
                .iter()
                .copied()
                .chain(ui_emoji)
                .chain(ui_cascade)
                .chain(stack[split..].iter().copied())
                .chain(cascade.filter(|family| Some(*family) != ui_cascade && !neutral))
                .map(QueryFamily::Id);
            if is_emoji {
                use core::iter::once;
                let emoji_family = QueryFamily::Generic(GenericFamily::Emoji);
                self.query.set_families(fonts.chain(once(emoji_family)));
                self.fonts_id = None;
                self.query_yields_font = None;
            } else if self.fonts_id != Some(fonts_id) {
                self.query.set_families(fonts);
                self.fonts_id = Some(fonts_id);
                self.query_yields_font = None;
            }

            let attrs = fontique::Attributes {
                width: style.font_width,
                weight: style.font_weight,
                style: style.font_style,
            };
            if self.attrs != attrs {
                self.query.set_attributes(attrs);
                self.attrs = attrs;
                self.query_yields_font = None;
            }
            self.primary_weight = stack
                .first()
                .and_then(|family| self.query.matched_weight(*family, attrs));
        }

        // Fall back to the last-resort font if the query doesn't yield a font (with a charmap) at
        // all. This is checked before the actual query below due to lifetime issues. While this is
        // not *too* expensive, once the new borrow checker (Polonius) is stable, we could remove
        // this check and do the last-resort scan after the failed query:
        // <https://blog.rust-lang.org/2026/08/04/enabling-polonius-alpha-on-nightly/>.
        let query = &mut *self.query;
        let query_yields_font = *self.query_yields_font.get_or_insert_with(|| {
            let mut yields_font = false;
            query.matches_with(|font| {
                if font.charmap().is_some() {
                    yields_font = true;
                    fontique::QueryStatus::Stop
                } else {
                    fontique::QueryStatus::Continue
                }
            });
            yields_font
        });
        if !query_yields_font {
            if matches!(self.last_resort_font, LastResortFont::Unresolved) {
                if let Some(font) = any_font(self.query) {
                    self.last_resort_font = LastResortFont::Resolved(FontInstance {
                        font: FontData {
                            data: font.blob,
                            index: font.index,
                        },
                        synthesis: font.synthesis,
                        named_instance: font.named_instance,
                        instance_weight: None,
                        metrics_font: None,
                        own_variations: false,
                    });
                } else {
                    self.last_resort_font = LastResortFont::Unavailable;
                }

                self.fonts_id = None;
            }

            return if let LastResortFont::Resolved(ref font) = self.last_resort_font {
                Some(font.as_ref())
            } else {
                None
            };
        }

        let mut selected_font: Option<QueryFont> = None;
        let mut best_coverage = Coverage::NONE;
        // WAFTMAIL: an emoji cluster with U+FE0F asks for emoji presentation, which WebKit
        // only takes from colour glyphs (`ResolvedEmojiPolicy::RequireEmoji`): "✈️" after the
        // system UI font is Apple Color Emoji's, not San Francisco's outline ✈.
        let require_color =
            is_emoji && cluster.chars().iter().any(|c| c.ch == '\u{FE0F}');

        self.query.matches_with(|font| {
            if require_color && !font.has_color_glyphs() {
                return fontique::QueryStatus::Continue;
            }
            // Only create the charmap if the character is the unicode range, as the the range check
            // is a lot cheaper than creating the charmap. That matters if families are split into
            // many subsets.
            let mut charmap = None;
            let coverage = cluster.calculate_coverage(|ch| {
                font.in_unicode_range(ch)
                    && charmap
                        .get_or_insert_with(|| font.charmap())
                        .as_ref()
                        .and_then(|charmap| charmap.map(ch))
                        // Any non-zero value indicates the existence of a glyph.
                        .is_some_and(|g| g != 0)
            });
            if let Some(None) = charmap {
                return fontique::QueryStatus::Continue;
            }
            if coverage > best_coverage {
                selected_font = Some(font.clone());
                best_coverage = coverage;

                if coverage.is_complete() {
                    fontique::QueryStatus::Stop
                } else {
                    fontique::QueryStatus::Continue
                }
            } else {
                if selected_font.is_none() {
                    selected_font = Some(font.clone());
                }
                fontique::QueryStatus::Continue
            }
        });

        // WAFTMAIL: the font came from fontique's script fallbacks, not the style's families:
        // WebKit has no such list, it asks the platform for these very characters (→ in
        // Helvetica takes Lucida Grande there, not the Times New Roman of the Latin fallbacks).
        let from_fallbacks = cfg!(target_os = "macos")
            && !is_emoji
            && selected_font.as_ref().is_some_and(|font| {
                let style = &self.styles[self.style_index as usize];
                let stack = self.rcx.stack(style.font_family).unwrap_or(&[]);
                let family = font.family.0;
                !stack.contains(&family)
                    && Some(family) != self.cascade.0
                    && (neutral || Some(family) != self.cascade.1)
            });
        // WAFTMAIL: no font in the stack has the cluster's characters (e.g. U+2610 BALLOT BOX
        // in the system font): ask the platform's cascade list for these very characters, as
        // WebKit's `systemFallbackForCharacters` does, instead of drawing missing glyphs.
        if (!best_coverage.is_complete() || from_fallbacks) && !is_emoji {
            let text = platform_lookup_text(cluster);
            let style = &self.styles[self.style_index as usize];
            let primary = self
                .rcx
                .stack(style.font_family)
                .and_then(|stack| stack.first().copied());
            if !text.is_empty() {
                if let Some(family) =
                    self.query
                        .cascade_family(primary, &text, self.segment_locale.as_deref())
                {
                    self.query.set_families([QueryFamily::Id(family)]);
                    // The style's families are set again for the next cluster.
                    self.fonts_id = None;
                    self.query_yields_font = None;
                    let mut found = None;
                    self.query.matches_with(|font| {
                        let mut charmap = None;
                        let coverage = cluster.calculate_coverage(|ch| {
                            charmap
                                .get_or_insert_with(|| font.charmap())
                                .as_ref()
                                .and_then(|charmap| charmap.map(ch))
                                .is_some_and(|g| g != 0)
                        });
                        if coverage > best_coverage || (from_fallbacks && coverage.is_complete()) {
                            found = Some(font.clone());
                            fontique::QueryStatus::Stop
                        } else {
                            fontique::QueryStatus::Continue
                        }
                    });
                    if found.is_some() {
                        selected_font = found;
                    }
                }
            }
        }

        // WAFTMAIL: WebKit expands `system-ui` into the UI font followed by CoreText's
        // cascade list for the locale, ahead of the families after it (see
        // `Query::ui_list_family`). Characters of a script take the list's font for the
        // script (the cascade family above); punctuation and symbols the UI font lacks take
        // the list's font for themselves, which may differ from the script's or from a named
        // family after `system-ui`: ✂ and ⓐ are Hiragino's interface face, ❤ is Menlo's.
        if cfg!(target_os = "macos") && neutral && !is_emoji {
            let style = &self.styles[self.style_index as usize];
            let stack = self.rcx.stack(style.font_family).unwrap_or(&[]);
            if let Some(ui_index) = stack.iter().position(|id| self.ui_families.contains(id))
                && selected_font
                    .as_ref()
                    .is_none_or(|font| !stack[..=ui_index].contains(&font.family.0))
            {
                let text = platform_lookup_text(cluster);
                if !text.is_empty()
                    && let Some(family) =
                        self.query.ui_list_family(&text, self.segment_locale.as_deref())
                    && selected_font.as_ref().is_none_or(|font| font.family.0 != family)
                {
                    self.query.set_families([QueryFamily::Id(family)]);
                    // The style's families are set again for the next cluster.
                    self.fonts_id = None;
                    self.query_yields_font = None;
                    let mut found = None;
                    self.query.matches_with(|font| {
                        let mut charmap = None;
                        let coverage = cluster.calculate_coverage(|ch| {
                            charmap
                                .get_or_insert_with(|| font.charmap())
                                .as_ref()
                                .and_then(|charmap| charmap.map(ch))
                                .is_some_and(|g| g != 0)
                        });
                        if coverage.is_complete() {
                            found = Some(font.clone());
                            fontique::QueryStatus::Stop
                        } else {
                            fontique::QueryStatus::Continue
                        }
                    });
                    if found.is_some() {
                        selected_font = found;
                    }
                }
            }
        }

        let mut own_variations = false;
        // WAFTMAIL: the system UI font WebKit makes for a Chinese or Japanese locale (the
        // element's, else the user's first language) hides `[`, `]`, `·`, `“`, `”`, `①` and a
        // few more from its character map, so they take the platform's fallback from it: the
        // hidden CJK Symbols Fallback face (`·` is 0.48em there, 0.28em in SF), even with
        // PingFang SC named after `system-ui`. Only when the UI font is the one picked: a
        // family before it in the stack that has the character keeps it. And only at weights
        // 400 and 700, which WebKit gets as the UI font itself (regular and emphasized);
        // other weights are San Francisco at that weight, which keeps them (measured at
        // every hundred from 100 to 900).
        let weight = self.attrs.weight.value();
        if cfg!(target_os = "macos")
            && !is_emoji
            && ((weight - 400.0).abs() < 0.5 || (weight - 700.0).abs() < 0.5)
            && let Some(selected) = &selected_font
            && self.ui_families.contains(&selected.family.0)
        {
            let locale = self.segment_locale.as_deref();
            let mut text = alloc::string::String::new();
            let mut hidden = true;
            for c in cluster.chars() {
                if !c.contributes_to_shaping || c.is_control_character {
                    continue;
                }
                if c.ch.is_ascii_alphanumeric()
                    || c.ch.is_whitespace()
                    || !self.query.ui_font_lacks(c.ch, locale)
                {
                    hidden = false;
                    break;
                }
                text.push(c.ch);
            }
            if hidden
                && !text.is_empty()
                && let Some(family) =
                    self.query.cascade_family(Some(selected.family.0), &text, locale)
                && family != selected.family.0
            {
                self.query.set_families([QueryFamily::Id(family)]);
                // The style's families are set again for the next cluster.
                self.fonts_id = None;
                self.query_yields_font = None;
                let mut found = None;
                self.query.matches_with(|font| {
                    let mut charmap = None;
                    let coverage = cluster.calculate_coverage(|ch| {
                        charmap
                            .get_or_insert_with(|| font.charmap())
                            .as_ref()
                            .and_then(|charmap| charmap.map(ch))
                            .is_some_and(|g| g != 0)
                    });
                    if coverage.is_complete() {
                        found = Some(font.clone());
                        fontique::QueryStatus::Stop
                    } else {
                        fontique::QueryStatus::Continue
                    }
                });
                if let Some(mut font) = found {
                    // CoreText creates it as the face's own instance (the weight of the
                    // instance the UI font's weight picks, the optical size at the axis
                    // default), not at the style's weight or optical size.
                    let synthesis = font.synthesis;
                    let own = font
                        .instance_weight_for(weight)
                        .map_or(fontique::Synthesis::default(), |weight| {
                            fontique::Synthesis::default().with_weight(weight)
                        });
                    font.synthesis = own
                        .with_embolden(synthesis.embolden())
                        .with_skew(synthesis.skew().map_or(0, |skew| skew as i8));
                    selected_font = Some(font);
                    own_variations = true;
                }
            }
        }

        // WAFTMAIL: a font from outside the style's families is a fallback, which CoreText
        // creates as the instance nearest the primary font's weight (PingFang Semibold after
        // Arial Bold); a family's own font is its regular instance.
        let instance_weight = selected_font.as_ref().and_then(|font| {
            let style = &self.styles[self.style_index as usize];
            let stack = self.rcx.stack(style.font_family).unwrap_or(&[]);
            if stack.contains(&font.family.0) {
                None
            } else {
                self.primary_weight
            }
        });
        // WAFTMAIL: an emoji whose first character is text on its own ("❤️") sizes the line
        // with the font that character has on its own (see `FontInstance::metrics_font`), and
        // so does a character with the text presentation selector whose font lacks the
        // selector ("❤︎" after the system UI font: Zapf Dingbats drawn, Menlo's line).
        self.selected_metrics = None;
        if cfg!(target_os = "macos")
            && ((is_emoji && !cluster.leading_is_emoji_presentation())
                || (!is_emoji && cluster.chars().iter().any(|c| c.ch == '\u{FE0E}')))
            && let (Some(selected), Some(first)) = (&selected_font, cluster.chars().first())
            && let Some(text_font) = self.text_font_for(first.ch)
            && (text_font.blob.id() != selected.blob.id() || text_font.index != selected.index)
        {
            self.selected_metrics = Some(FontData {
                data: text_font.blob,
                index: text_font.index,
            });
        }
        // WAFTMAIL: a face found behind a virtual font of the system UI font's cascade list
        // is shaped without the style's variations, as WebKit shapes the virtual font, which
        // has no axes (SF Bangla at its default optical size).
        if !own_variations
            && cfg!(target_os = "macos")
            && let Some(selected) = &selected_font
            && !self
                .rcx
                .stack(self.styles[self.style_index as usize].font_family)
                .unwrap_or(&[])
                .contains(&selected.family.0)
            && self.query.is_virtual_cascade_family(selected.family.0)
        {
            own_variations = true;
        }
        self.selected = selected_font;
        self.selected_own_variations = own_variations;
        let metrics_font = self.selected_metrics.as_ref();
        self.selected.as_ref().map(|font| FontInstanceRef {
            data: &font.blob,
            index: font.index,
            synthesis: &font.synthesis,
            named_instance: font.named_instance,
            instance_weight,
            metrics_font,
            own_variations: self.selected_own_variations,
        })
    }
}

impl<B: Brush> FontSelector<'_, '_, B> {
    /// WAFTMAIL: the font WebKit gives `ch` on its own (`FontCascade::glyphDataForCharacter`):
    /// the first of the style's families (with the platform cascade families inserted as
    /// `select_font` does) that has it, else the platform's cascade for it. Leaves the query's
    /// families to be set again for the next cluster.
    fn text_font_for(&mut self, ch: char) -> Option<QueryFont> {
        let style = &self.styles[self.style_index as usize];
        let stack = self.rcx.stack(style.font_family).unwrap_or(&[]);
        let ui_index = stack.iter().position(|id| self.ui_families.contains(id));
        let split = ui_index.map_or(stack.len(), |index| index + 1);
        let (ui_cascade, cascade) = self.cascade;
        let families: SmallVec<[fontique::FamilyId; 8]> = stack[..split]
            .iter()
            .copied()
            .chain(ui_cascade)
            .chain(stack[split..].iter().copied())
            .chain(cascade.filter(|family| Some(*family) != ui_cascade))
            .collect();
        let primary = stack.first().copied();
        self.fonts_id = None;
        self.query_yields_font = None;
        let covers = |font: &QueryFont| {
            font.in_unicode_range(ch)
                && font
                    .charmap()
                    .and_then(|charmap| charmap.map(ch))
                    .is_some_and(|glyph| glyph != 0)
        };
        let mut found = None;
        self.query
            .set_families(families.iter().copied().map(QueryFamily::Id));
        self.query.matches_with(|font| {
            // Only the style's families: the query's script fallbacks come after them.
            if families.contains(&font.family.0) && covers(font) {
                found = Some(font.clone());
                fontique::QueryStatus::Stop
            } else {
                fontique::QueryStatus::Continue
            }
        });
        if found.is_some() {
            return found;
        }
        let mut text = [0_u8; 4];
        let family =
            self.query
                .cascade_family(primary, ch.encode_utf8(&mut text), self.segment_locale.as_deref())?;
        self.query.set_families([QueryFamily::Id(family)]);
        self.query.matches_with(|font| {
            if font.family.0 == family && covers(font) {
                found = Some(font.clone());
                fontique::QueryStatus::Stop
            } else {
                fontique::QueryStatus::Continue
            }
        });
        found
    }
}

/// WAFTMAIL: the platform cascade family for text of `script` after `primary`, for scripts
/// a Latin primary font usually lacks.
/// WAFTMAIL: whether all of the cluster's shaped characters have script Common or Inherited
/// (punctuation, symbols, digits, combining marks), so that it isn't text of the segment's
/// script.
fn cluster_is_script_neutral(cluster: &CharCluster) -> bool {
    use icu_properties::{CodePointMapData, props::Script};
    let scripts = CodePointMapData::<Script>::new();
    cluster
        .chars()
        .iter()
        .filter(|c| c.contributes_to_shaping && !c.is_control_character)
        .all(|c| matches!(scripts.get(c.ch), Script::Common | Script::Inherited))
}

/// WAFTMAIL: the cluster's text for asking the platform for a font: its shaping characters
/// and its variation selectors. WebKit looks for a font that renders the whole sequence
/// (`FontCascade::fontForCombiningCharacterSequence`), so "❤︎" (U+2764 U+FE0E) after the
/// system UI font skips Menlo, which has U+2764 but no U+FE0E, for Zapf Dingbats.
fn platform_lookup_text(cluster: &CharCluster) -> alloc::string::String {
    cluster
        .chars()
        .iter()
        .filter(|c| {
            (c.contributes_to_shaping && !c.is_control_character)
                || matches!(c.ch, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
        })
        .map(|c| c.ch)
        .collect()
}

/// The family the platform's cascade gives `script` after `primary`, looked up with `ch`, a
/// letter of the script in the text (the cluster that starts the run of the script), else the
/// first letter of fontique's sample for it. Samples start with rare letters (U+0980, U+0D00)
/// the fonts the platform prefers for the script may lack: Malayalam takes Malayalam Sangam
/// MN after the system UI font in WebKit, which has no U+0D00.
fn cascade_family(
    query: &mut Query<'_>,
    primary: Option<fontique::FamilyId>,
    script: Option<fontique::Script>,
    ch: Option<char>,
    locale: Option<&str>,
) -> Option<fontique::FamilyId> {
    use fontique::ScriptExt;
    let script = script?;
    if matches!(&script.to_bytes(), b"Latn" | b"Zyyy" | b"Zinh" | b"Zzzz") {
        return None;
    }
    let mut buffer = [0_u8; 4];
    let text = match ch {
        Some(ch) => &*ch.encode_utf8(&mut buffer),
        None => {
            let sample = script.sample()?;
            // One character is enough to pick the family and keeps the cache small.
            let end = sample.char_indices().nth(1).map_or(sample.len(), |(i, _)| i);
            &sample[..end]
        }
    };
    query.cascade_family(primary, text, locale)
}

/// Just query for any generic family's font from the font collection.
///
/// This sets generic families on `query`, so callers need to make sure to set families back again.
/// This returns `None` if it doesn't find any fonts, but note this only checks generic families.
///
/// This can be used to have a font at hand for shaping, in case more sophisticated font querying
/// returns no fonts.
fn any_font(query: &mut Query<'_>) -> Option<QueryFont> {
    let mut found = None;

    // Try the system's generic text families.
    //
    // At this point, the font itself doesn't really matter: we mostly just need any font to work
    // with. This has a cost, as it extends our query's candidate font families with all the generic
    // families registered on the system. A better future may be to allow users to register some
    // last resort in `fontique`, or pass it directly to `parley`.
    query.set_families([
        QueryFamily::Generic(GenericFamily::SansSerif),
        QueryFamily::Generic(GenericFamily::Serif),
        QueryFamily::Generic(GenericFamily::Monospace),
    ]);
    query.matches_with(
        #[inline]
        |font: &QueryFont| {
            found = Some(font.clone());
            fontique::QueryStatus::Stop
        },
    );

    found
}
