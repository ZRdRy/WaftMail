// Copyright 2024 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Query support.

use crate::{Charmap, CharmapIndex, UnicodeRangeSet};

use super::super::{Collection, SourceCache, matching::match_fonts};

use alloc::vec::Vec;
use parlance::Script;
use smallvec::SmallVec;

use super::{
    super::{Attributes, Blob, FallbackKey, FamilyId, FamilyInfo, GenericFamily, Synthesis},
    Inner,
};

#[derive(Clone, Default)]
pub(super) struct QueryState {
    families: Vec<CachedFamily>,
    fallback_families: Vec<CachedFamily>,
}

impl QueryState {
    fn clear(&mut self) {
        self.families.clear();
        self.fallback_families.clear();
    }
}

/// State for font selection.
///
/// Instances of this can be obtained from [`Collection::query`].
pub struct Query<'a> {
    collection: &'a mut Inner,
    state: &'a mut QueryState,
    source_cache: &'a mut SourceCache,
    attributes: Attributes,
    fallbacks: Option<FallbackKey>,
}

impl<'a> Query<'a> {
    pub(super) fn new(collection: &'a mut Collection, source_cache: &'a mut SourceCache) -> Self {
        collection.query_state.clear();
        Self {
            collection: &mut collection.inner,
            state: &mut collection.query_state,
            source_cache,
            attributes: Attributes::default(),
            fallbacks: None,
        }
    }

    /// Sets the ordered sequence of families to match against.
    pub fn set_families<'f, I>(&mut self, families: I)
    where
        I: IntoIterator,
        I::Item: Into<QueryFamily<'f>>,
    {
        self.state.families.clear();
        for family in families {
            let family = family.into();
            match family {
                QueryFamily::Named(name) => {
                    if let Some(id) = self.collection.family_id(name) {
                        self.state.families.push(CachedFamily::new(id));
                    }
                }
                QueryFamily::Id(id) => {
                    self.state.families.push(CachedFamily::new(id));
                }
                QueryFamily::Generic(generic) => {
                    for id in self.collection.generic_families(generic) {
                        self.state.families.push(CachedFamily::new(id));
                    }
                }
            }
        }
    }

    /// Sets the primary attributes to match against.
    pub fn set_attributes(&mut self, attributes: Attributes) {
        if self.attributes != attributes {
            for family in &mut self.state.families {
                family.clear_fonts();
            }
            for family in &mut self.state.fallback_families {
                family.clear_fonts();
            }
            self.attributes = attributes;
        }
    }

    /// WAFTMAIL: see `Inner::cascade_family`.
    pub fn cascade_family(
        &mut self,
        primary: Option<FamilyId>,
        text: &str,
        locale: Option<&str>,
    ) -> Option<FamilyId> {
        self.collection.cascade_family(primary, text, locale)
    }

    /// WAFTMAIL: whether `family` was found behind a virtual font of the system UI font's
    /// cascade list, whose face WebKit shapes without the style's variations. Always `false`
    /// off Apple platforms.
    pub fn is_virtual_cascade_family(&mut self, family: FamilyId) -> bool {
        #[cfg(all(feature = "system", target_vendor = "apple"))]
        {
            return self
                .collection
                .family_name(family)
                .is_some_and(crate::backend::coretext_is_virtual_cascade_family);
        }
        #[allow(unreachable_code)]
        {
            let _ = family;
            false
        }
    }

    /// WAFTMAIL: see `Inner::ui_list_family`.
    pub fn ui_list_family(&mut self, text: &str, locale: Option<&str>) -> Option<FamilyId> {
        self.collection.ui_list_family(text, locale)
    }

    /// WAFTMAIL: whether the system UI font made for `locale` (the user's languages when
    /// `None`) has no glyph for `ch`, which its real character map may have: made for Chinese
    /// or Japanese it hides a few symbols, for its cascade to give them the CJK Symbols
    /// Fallback face. Always `false` off Apple platforms.
    pub fn ui_font_lacks(&self, ch: char, locale: Option<&str>) -> bool {
        #[cfg(all(feature = "system", target_vendor = "apple"))]
        {
            return crate::backend::coretext_ui_font_lacks(ch, locale);
        }
        #[allow(unreachable_code)]
        {
            let _ = (ch, locale);
            false
        }
    }

    /// WAFTMAIL: the weight of the font `family` gives for `attributes`, for the instance the
    /// platform picks when it falls back from that font (see Parley's `FontInstance`).
    ///
    /// On Apple platforms this is the weight trait CoreText gives the face, which it picks the
    /// fallback by (see `backend::coretext_face_weights`).
    pub fn matched_weight(&mut self, family: FamilyId, attributes: Attributes) -> Option<f32> {
        let family = self.collection.family(family)?;
        let font = family.match_font(attributes.width, attributes.style, attributes.weight, true)?;
        #[cfg(all(feature = "system", target_vendor = "apple"))]
        if let Some((_, Some(weight))) = super::coretext_face_weights(font) {
            return Some(weight);
        }
        Some(font.weight().value())
    }

    /// Sets the script and locale for fallback fonts.
    pub fn set_fallbacks(&mut self, key: impl Into<FallbackKey>) {
        let key = key.into();
        if self.fallbacks != Some(key) {
            self.state.fallback_families.clear();
            self.state.fallback_families.extend(
                self.collection
                    .fallback_families(key)
                    .map(CachedFamily::new),
            );
            // HACK: always add a Han font to the fallback list to capture
            // punctuation in the common script
            // See <https://github.com/linebender/parley/issues/597>
            self.state.fallback_families.extend(
                self.collection
                    .fallback_families(FallbackKey::new(Script::from_bytes(*b"Hani"), None))
                    .map(CachedFamily::new),
            );
            self.fallbacks = Some(key);
        }
    }

    /// Invokes the given callback with all fonts that match the current
    /// settings.
    ///
    /// Return [`QueryStatus::Stop`] to end iterating over the matching
    /// fonts or [`QueryStatus::Continue`] to continue iterating.
    pub fn matches_with<'q>(&'q mut self, mut f: impl FnMut(&'q QueryFont) -> QueryStatus) {
        for family in self
            .state
            .families
            .iter_mut()
            .chain(self.state.fallback_families.iter_mut())
        {
            match &mut family.family {
                Entry::Error => continue,
                Entry::Ok(..) => {}
                status @ Entry::Vacant => {
                    if let Some(info) = self.collection.family(family.id) {
                        *status = Entry::Ok(info);
                    } else {
                        *status = Entry::Error;
                        continue;
                    }
                }
            }
            let Entry::Ok(family_info) = &family.family else {
                continue;
            };
            let bucket = load_bucket(
                family_info,
                self.attributes,
                &mut family.best,
                self.source_cache,
            );
            let mut fonts = bucket.iter();
            let mut default = Some(&mut family.default);
            while let Some(font) = fonts.next().or_else(|| {
                load_font(
                    family_info,
                    self.attributes,
                    default.take()?,
                    self.source_cache,
                )
            }) {
                if font.family.1 == family_info.default_font_index() {
                    default = None;
                }
                if f(font) == QueryStatus::Stop {
                    return;
                }
            }
        }
    }

    /// Returns the [first available font] for the current settings: the first
    /// font that [`matches_with`](Self::matches_with) would yield, if any.
    ///
    /// As in CSS, fonts whose [unicode range] excludes U+0020 SPACE are skipped.
    ///
    /// [first available font]: https://drafts.csswg.org/css-fonts-4/#first-available-font
    /// [unicode range]: crate::FontInfoOverride::unicode_range
    pub fn first_available_font(&mut self) -> Option<QueryFont> {
        let mut found = None;
        self.matches_with(|font| {
            if !font.in_unicode_range(' ') {
                return QueryStatus::Continue;
            }
            found = Some(font.clone());
            QueryStatus::Stop
        });
        found
    }
}

impl Drop for Query<'_> {
    fn drop(&mut self) {
        self.state.clear();
    }
}

/// Determines whether a font query operation will continue.
///
/// See [`Query::matches_with`].
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum QueryStatus {
    /// Query should continue with the next font.
    Continue,
    /// Query should stop.
    Stop,
}

/// Family descriptor for a font query.
///
/// This allows [`Query::set_families`] to
/// take a variety of family types.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum QueryFamily<'a> {
    /// A named font family.
    Named(&'a str),
    /// An identifier for a font family.
    Id(FamilyId),
    /// A generic font family.
    Generic(GenericFamily),
}

impl<'a> From<&'a str> for QueryFamily<'a> {
    fn from(value: &'a str) -> Self {
        Self::Named(value)
    }
}

impl From<FamilyId> for QueryFamily<'static> {
    fn from(value: FamilyId) -> Self {
        Self::Id(value)
    }
}

impl From<GenericFamily> for QueryFamily<'static> {
    fn from(value: GenericFamily) -> Self {
        Self::Generic(value)
    }
}

/// Candidate font generated by a [`Query`].
#[derive(Clone, Debug)]
pub struct QueryFont {
    /// Family identifier and index of the font in the family font list.
    pub family: (FamilyId, usize),
    /// Blob containing the font data.
    pub blob: Blob<u8>,
    /// Index of a font in a font collection (`ttc`) file.
    pub index: u32,
    /// Synthesis suggestions for this font based on the requested attributes.
    pub synthesis: Synthesis,
    /// Data used for constructing a character map for this font.
    pub charmap_index: CharmapIndex,
    /// The codepoints the font may be used for.
    ///
    /// See [`FontInfoOverride::unicode_range`](crate::FontInfoOverride::unicode_range).
    pub unicode_range: Option<UnicodeRangeSet>,
    /// WAFTMAIL: a variable font's named instance selected by its PostScript or full name
    /// (see [`FontInfo::is_named_instance`](crate::FontInfo::is_named_instance)).
    pub named_instance: bool,
}

impl QueryFont {
    /// WAFTMAIL: whether the font has colour glyphs (an `sbix`, `COLR`, `CBDT` or `SVG `
    /// table), as emoji presentation asks for.
    pub fn has_color_glyphs(&self) -> bool {
        use read_fonts::types::Tag;
        read_fonts::FontRef::from_index(self.blob.as_ref(), self.index).is_ok_and(|face| {
            [b"sbix", b"COLR", b"CBDT", b"SVG "]
                .iter()
                .any(|tag| face.table_data(Tag::new(tag)).is_some())
        })
    }

    /// WAFTMAIL: the `wght` coordinate of the variable font's named instance CoreText falls
    /// back to after a font of CSS weight `weight`: the instance whose subfamily name is the
    /// CoreText weight nearest it (UltraLight 100, Thin 200, Light 300, Regular 400, Medium
    /// 500, Semibold 600, Bold 700, Heavy 800, Black 900; the descriptors CoreText makes for
    /// CJKSymbolsFallback.ttc's instances have these weight traits). `None` for a font with
    /// no such instances.
    pub fn instance_weight_for(&self, weight: f32) -> Option<f32> {
        use read_fonts::TableProvider;
        use read_fonts::types::Tag;
        const NAMED: [(&str, f32); 11] = [
            ("ultralight", 100.0),
            ("extralight", 100.0),
            ("thin", 200.0),
            ("light", 300.0),
            ("regular", 400.0),
            ("medium", 500.0),
            ("semibold", 600.0),
            ("bold", 700.0),
            ("heavy", 800.0),
            ("extrabold", 800.0),
            ("black", 900.0),
        ];
        let face = read_fonts::FontRef::from_index(self.blob.as_ref(), self.index).ok()?;
        let name = face.name().ok()?;
        let fvar = face.fvar().ok()?;
        let axes = fvar.axes().ok()?;
        let weight_axis = axes.iter().position(|axis| axis.axis_tag() == Tag::new(b"wght"))?;
        let instances = fvar.instances().ok()?;
        let mut best: Option<(f32, f32)> = None;
        for index in 0..instances.len() {
            let Ok(instance) = instances.get(index) else {
                continue;
            };
            let Some(subfamily) = name
                .name_record()
                .iter()
                .find(|record| record.name_id() == instance.subfamily_name_id)
                .and_then(|record| record.string(name.string_data()).ok())
                .map(|string| {
                    string
                        .chars()
                        .filter(|ch| !ch.is_whitespace() && *ch != '-')
                        .flat_map(char::to_lowercase)
                        .collect::<alloc::string::String>()
                })
            else {
                continue;
            };
            let Some(named) = NAMED.iter().find(|(n, _)| *n == subfamily).map(|(_, w)| *w)
            else {
                continue;
            };
            let Some(coordinate) = instance.coordinates.get(weight_axis).map(|c| c.get().to_f32())
            else {
                continue;
            };
            let distance = (named - weight).abs();
            if best.is_none_or(|(d, _)| distance < d) {
                best = Some((distance, coordinate));
            }
        }
        best.map(|(_, coordinate)| coordinate)
    }

    /// Attempts to construct a [Charmap] for this font.
    ///
    /// This maps all codepoints the font has glyphs for, including those outside its
    /// [unicode range](Self::unicode_range).
    #[inline]
    pub fn charmap(&self) -> Option<Charmap<'_>> {
        self.charmap_index.charmap(self.blob.as_ref())
    }

    /// Returns `true` if the font may be used for the given codepoint, see
    /// [`FontInfoOverride::unicode_range`](crate::FontInfoOverride::unicode_range).
    ///
    /// This doesn't mean the font has a glyph for it.
    #[inline]
    pub fn in_unicode_range(&self, codepoint: impl Into<u32>) -> bool {
        let unicode_range = self.unicode_range.as_ref();
        unicode_range.is_none_or(|set| set.contains(codepoint))
    }

    /// Loads the font at `index` in `family`.
    fn load(
        family: &FamilyInfo,
        index: usize,
        attributes: Attributes,
        source_cache: &mut SourceCache,
    ) -> Option<Self> {
        let font_info = family.fonts().get(index)?;
        Some(Self {
            family: (family.id(), index),
            blob: font_info.load(Some(source_cache))?,
            index: font_info.index(),
            synthesis: font_info.synthesis(attributes.width, attributes.style, attributes.weight),
            charmap_index: font_info.charmap_index(),
            unicode_range: font_info.unicode_range().cloned(),
            named_instance: font_info.is_named_instance(),
        })
    }
}

/// Loads every font in `family` matching `attributes` (all coverage variants of the best match).
fn load_bucket<'a>(
    family: &FamilyInfo,
    attributes: Attributes,
    bucket: &'a mut Entry<SmallVec<[QueryFont; 1]>>,
    source_cache: &mut SourceCache,
) -> &'a [QueryFont] {
    match bucket {
        Entry::Error => &[],
        Entry::Ok(fonts) => fonts,
        status @ Entry::Vacant => {
            *status = Entry::Error;
            let indices = match_fonts(
                family.fonts(),
                attributes.width,
                attributes.style,
                attributes.weight,
                true,
            );
            let fonts: SmallVec<[QueryFont; 1]> = indices
                .filter_map(|index| QueryFont::load(family, index, attributes, source_cache))
                .collect();
            if fonts.is_empty() {
                return &[];
            }
            *status = Entry::Ok(fonts);
            let Entry::Ok(fonts) = status else {
                unreachable!()
            };
            fonts
        }
    }
}

fn load_font<'a>(
    family: &FamilyInfo,
    attributes: Attributes,
    font: &'a mut Entry<QueryFont>,
    source_cache: &mut SourceCache,
) -> Option<&'a QueryFont> {
    match font {
        Entry::Error => None,
        Entry::Ok(font) => Some(font),
        status @ Entry::Vacant => {
            // Set to error in case we fail. This simplifies
            // the following code.
            *status = Entry::Error;
            let family_index = family.default_font_index();
            *status = Entry::Ok(QueryFont::load(
                family,
                family_index,
                attributes,
                source_cache,
            )?);
            if let Entry::Ok(font) = status {
                Some(font)
            } else {
                None
            }
        }
    }
}

#[derive(Clone)]
struct CachedFamily {
    id: FamilyId,
    family: Entry<FamilyInfo>,
    best: Entry<SmallVec<[QueryFont; 1]>>,
    default: Entry<QueryFont>,
}

impl CachedFamily {
    fn new(id: FamilyId) -> Self {
        Self {
            id,
            family: Entry::Vacant,
            best: Entry::Vacant,
            default: Entry::Vacant,
        }
    }

    fn clear_fonts(&mut self) {
        self.best = Entry::Vacant;
        self.default = Entry::Vacant;
    }
}

#[derive(Clone)]
enum Entry<T> {
    Ok(T),
    Vacant,
    Error,
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;
    use linebender_resource_handle::Blob;

    use crate::{Collection, QueryStatus, SourceCache};

    #[test]
    fn unicode_range() {
        use crate::{CollectionOptions, FontInfoOverride, UnicodeRangeSet};
        use alloc::sync::Arc;

        const ROBOTO: &[u8] =
            include_bytes!("../../../parley_dev/assets/fonts/roboto_fonts/Roboto-Regular.ttf");

        // One family of two fonts: an unrestricted one, and a later one for digits.
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        let digits = UnicodeRangeSet::new([0x35..=0x39, 0x30..=0x35, 0x32..=0x33, 0x660..=0x669]);
        for unicode_range in [None, Some(&digits)] {
            let info = FontInfoOverride {
                family_name: Some("Composite"),
                unicode_range,
                ..Default::default()
            };
            collection.register_fonts(Blob::new(Arc::new(ROBOTO.to_vec())), Some(info));
        }
        let mut source_cache = SourceCache::default();
        let mut query = collection.query(&mut source_cache);
        query.set_families(["Composite"]);

        // The later font is checked first.
        let mut selected_unrestricted = Vec::new();
        for ch in "a49 ".chars() {
            query.matches_with(|font| {
                if !font.in_unicode_range(ch) || font.charmap().unwrap().map(ch).is_none() {
                    return QueryStatus::Continue;
                }
                selected_unrestricted.push(font.in_unicode_range('a'));
                QueryStatus::Stop
            });
        }
        assert_eq!(selected_unrestricted, [true, false, false, true]);
        assert!(query.first_available_font().unwrap().in_unicode_range('a'));
    }
}
