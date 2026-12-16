// Copyright 2024 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Support for working with font collections.

mod query;

pub use query::{Query, QueryFamily, QueryFont, QueryStatus};

use crate::font::FontInfoOverride;

use super::SourceCache;

use super::{
    Blob, FontStyle, FontWeight, FontWidth, GenericFamily, Language, Script,
    backend::SystemFonts,
    fallback::{FallbackKey, FallbackMap},
    family::{FamilyId, FamilyInfo},
    family_name::{FamilyName, FamilyNameMap},
    font::FontInfo,
    generic::GenericFamilyMap,
    source::{SourceId, SourceInfo, SourceKind},
};
use crate::{AtomicCounter, CounterInt};
use alloc::{string::String, sync::Arc, vec::Vec};
use hashbrown::HashMap;
use read_fonts::types::NameId;
#[cfg(feature = "std")]
use std::path::Path;
#[cfg(feature = "std")]
use std::sync::{Mutex, atomic::Ordering};

type FamilyMap = HashMap<FamilyId, Option<FamilyInfo>>;

/// Options for a [font collection](Collection).
#[derive(Copy, Clone, Debug)]
pub struct CollectionOptions {
    /// If true, the font collection will use a secondary shared store
    /// guaranteeing that any changes to the collection will be
    /// visible to all clones.
    ///
    /// If the font collection will be used by a single thread, this is
    /// pure overhead and should be disabled.
    ///
    /// The default value is `false`.
    pub shared: bool,

    /// If true, the font collection will provide access to system fonts
    /// using platform specific APIs.
    ///
    /// The default value is `true`.
    pub system_fonts: bool,
}

impl Default for CollectionOptions {
    fn default() -> Self {
        Self {
            shared: false,
            system_fonts: true,
        }
    }
}

/// Collection of fonts.
#[derive(Clone)]
pub struct Collection {
    inner: Inner,
    query_state: query::QueryState,
}

impl Collection {
    /// Creates a new collection with the given options.
    ///
    /// If `fontique` was compiled with the `"system"` feature and
    /// [`CollectionOptions::system_fonts`] was set to `true` when
    /// creating this collection, then it will register the fonts
    /// available on the system.
    ///
    /// Additional fonts can be registered via [`Collection::register_fonts`]
    /// and providing it with the data for those fonts.
    pub fn new(options: CollectionOptions) -> Self {
        Self {
            inner: Inner::new(options),
            query_state: query::QueryState::default(),
        }
    }

    /// Converts an unshared collection into a shared collection
    #[cfg(feature = "std")]
    pub fn make_shared(&mut self) {
        self.inner.make_shared();
    }

    /// Load system fonts. If system fonts are already loaded then this does nothing.
    pub fn load_system_fonts(&mut self) {
        if self.inner.system.is_none() {
            self.inner.load_system_fonts();
        }
    }

    /// Loads all fonts contained within the specified directory(s)
    #[cfg(feature = "std")]
    pub fn load_fonts_from_paths(&mut self, paths: impl IntoIterator<Item = impl AsRef<Path>>) {
        self.inner.load_fonts_from_paths(paths);
    }

    /// Returns an iterator over all available family names in the collection.
    ///
    /// If `fontique` was compiled with the `"system"` feature, then it will
    /// include system fonts after the registered fonts.
    pub fn family_names(&mut self) -> impl Iterator<Item = &str> + '_ + Clone {
        self.inner.family_names()
    }

    /// Returns an iterator over all available family identifiers in the collection.
    ///
    /// If `fontique` was compiled with the `"system"` feature, then it will
    /// include system fonts after the registered fonts.
    pub fn family_ids(&mut self) -> impl Iterator<Item = FamilyId> + '_ + Clone {
        self.inner.family_ids()
    }

    /// Returns the family identifier for the given family name.
    pub fn family_id(&mut self, name: &str) -> Option<FamilyId> {
        self.inner.family_id(name)
    }

    /// Returns the family name for the given family identifier.
    pub fn family_name(&mut self, id: FamilyId) -> Option<&str> {
        self.inner.family_name(id)
    }

    /// WAFTMAIL: the family a CSS `font-family` name selects; see `Inner::css_family_id`.
    pub fn css_family_id(&mut self, name: &str) -> Option<FamilyId> {
        self.inner.css_family_id(name)
    }

    /// Returns the family object for the given family identifier.
    pub fn family(&mut self, id: FamilyId) -> Option<FamilyInfo> {
        self.inner.family(id)
    }

    /// Returns the family object for the given name.
    pub fn family_by_name(&mut self, name: &str) -> Option<FamilyInfo> {
        self.inner.family_by_name(name)
    }

    /// Returns an iterator over the family identifiers for the given
    /// generic family.
    pub fn generic_families(
        &mut self,
        family: GenericFamily,
    ) -> impl Iterator<Item = FamilyId> + '_ + Clone {
        self.inner.generic_families(family)
    }

    /// Replaces the set of family identifiers associated with the given generic
    /// family.
    pub fn set_generic_families(
        &mut self,
        generic: GenericFamily,
        families: impl Iterator<Item = FamilyId>,
    ) {
        self.inner.set_generic_families(generic, families);
    }

    /// Appends the set of family identifiers to the given generic family.
    pub fn append_generic_families(
        &mut self,
        generic: GenericFamily,
        families: impl Iterator<Item = FamilyId>,
    ) {
        self.inner.append_generic_families(generic, families);
    }

    /// Returns an iterator over the fallback families for the given
    /// key.
    pub fn fallback_families(
        &mut self,
        key: impl Into<FallbackKey>,
    ) -> impl Iterator<Item = FamilyId> + '_ + Clone {
        self.inner.fallback_families(key)
    }

    /// Replaces the set of family identifiers associated with the fallback
    /// key.
    pub fn set_fallbacks(
        &mut self,
        key: impl Into<FallbackKey>,
        families: impl Iterator<Item = FamilyId>,
    ) -> bool {
        self.inner.set_fallbacks(key, families)
    }

    /// Appends the set of family identifiers to the given fallback key.
    pub fn append_fallbacks(
        &mut self,
        key: impl Into<FallbackKey>,
        families: impl Iterator<Item = FamilyId>,
    ) -> bool {
        self.inner.append_fallbacks(key, families)
    }

    /// Returns an object for selecting fonts from this collection.
    pub fn query<'a>(&'a mut self, source_cache: &'a mut SourceCache) -> Query<'a> {
        Query::new(self, source_cache)
    }

    /// Registers all fonts that exist in the given data.
    ///
    /// Returns a list of pairs each containing the family identifier and fonts
    /// added to that family.
    ///
    /// Optionally, you can override various aspects of the font's metadata.
    ///
    /// When newly registered fonts join an existing family, they are placed before
    /// previously-registered fonts. This ordering can be useful, for example, for implementing CSS
    /// `@font-face` behavior, where faces defined later are checked first. See
    /// [CSS Fonts 4 § 4.5.1][css-composite-fonts].
    ///
    /// [css-composite-fonts]: https://www.w3.org/TR/css-fonts-4/#composite-fonlater
    pub fn register_fonts(
        &mut self,
        data: Blob<u8>,
        info_override: Option<FontInfoOverride<'_>>,
    ) -> Vec<(FamilyId, Vec<FontInfo>)> {
        self.inner.register_fonts(data, info_override)
    }

    /// Unregisters the font with the given attributes from the given family.
    ///
    /// Returns true if a font was removed from the family, false otherwise.
    pub fn unregister_font(
        &mut self,
        family: FamilyId,
        width: FontWidth,
        style: FontStyle,
        weight: FontWeight,
    ) -> bool {
        self.inner.unregister_font(family, width, style, weight)
    }

    /// Clears this collection. Un-registers all fonts previously registered via
    /// [`Self::register_fonts`], and unsets all previously-set generic families
    /// and fallbacks. This will not remove any system fonts.
    pub fn clear(&mut self) {
        self.inner.clear();
    }
}

impl Default for Collection {
    fn default() -> Self {
        Self::new(CollectionOptions::default())
    }
}

/// Collection of fonts.
#[derive(Clone)]
struct Inner {
    system: Option<System>,
    data: CommonData,
    #[allow(unused)]
    shared: Option<Arc<Shared>>,
    #[allow(unused)]
    shared_version: CounterInt,
    fallback_cache: FallbackCache,
    /// WAFTMAIL: the font files the system scan skipped that `platform_family` registered in
    /// this collection (each is registered once per collection, never again).
    #[cfg(all(feature = "system", target_vendor = "apple"))]
    platform_files: hashbrown::HashSet<std::path::PathBuf>,
}

impl Inner {
    /// WAFTMAIL: the family the platform's cascade list gives `text` after the family
    /// `primary` (see `backend::coretext::coretext_cascade`), registering the font's file if
    /// the system scan skipped it (macOS hides the UI variants of PingFang). Cached per
    /// (primary, text, locale). `None` off macOS or when nothing better is found.
    pub(crate) fn cascade_family(
        &mut self,
        primary: Option<FamilyId>,
        text: &str,
        locale: Option<&str>,
    ) -> Option<FamilyId> {
        #[cfg(all(feature = "system", target_vendor = "apple"))]
        {
            use std::collections::HashMap as StdHashMap;
            use std::string::String;
            std::thread_local! {
                static CASCADE: core::cell::RefCell<StdHashMap<(Option<String>, String, Option<String>), Option<(String, Option<std::path::PathBuf>)>>> =
                    core::cell::RefCell::new(StdHashMap::new());
            }
            let primary_name: Option<String> =
                primary.and_then(|id| self.family_name(id).map(|name| name.into()));
            let key = (primary_name.clone(), String::from(text), locale.map(String::from));
            let found = CASCADE.with(|cache| {
                cache
                    .borrow_mut()
                    .entry(key)
                    .or_insert_with(|| {
                        crate::backend::coretext_cascade(primary_name.as_deref(), text, locale)
                    })
                    .clone()
            })?;
            return self.platform_family(found);
        }
        #[allow(unreachable_code)]
        {
            let _ = (primary, text, locale);
            None
        }
    }

    /// WAFTMAIL: the family of the first font of the system UI font's cascade list that has
    /// every character of `text` (see `backend::coretext::coretext_ui_list_font`), which
    /// WebKit puts right after `system-ui` in the stack. Unlike `cascade_family`, `None` when
    /// no font of the list has them. Cached per (text, locale).
    pub(crate) fn ui_list_family(&mut self, text: &str, locale: Option<&str>) -> Option<FamilyId> {
        #[cfg(all(feature = "system", target_vendor = "apple"))]
        {
            use std::collections::HashMap as StdHashMap;
            use std::string::String;
            std::thread_local! {
                static LIST: core::cell::RefCell<StdHashMap<(String, Option<String>), Option<(String, Option<std::path::PathBuf>)>>> =
                    core::cell::RefCell::new(StdHashMap::new());
            }
            let key = (String::from(text), locale.map(String::from));
            let found = LIST.with(|cache| {
                cache
                    .borrow_mut()
                    .entry(key)
                    .or_insert_with(|| crate::backend::coretext_ui_list_font(text, locale))
                    .clone()
            })?;
            return self.platform_family(found);
        }
        #[allow(unreachable_code)]
        {
            let _ = (text, locale);
            None
        }
    }

    /// WAFTMAIL: the family of a font the platform found, by its family name and file,
    /// registering the file if the system scan skipped it.
    #[cfg(all(feature = "system", target_vendor = "apple"))]
    fn platform_family(
        &mut self,
        (family, path): (String, Option<std::path::PathBuf>),
    ) -> Option<FamilyId> {
        if let Some(id) = self.family_id(&family) {
            return Some(id);
        }
        let path = path?;
        // Once per collection: a set kept per thread instead left every later collection made
        // on that thread without the family (the next mail's document, or another thread's
        // copy of the same one), so which font a mail got depended on what was laid out before.
        if self.platform_files.insert(path.clone()) {
            let file = std::fs::File::open(&path).ok()?;
            // SAFETY: system font files are not modified while mapped.
            let mapped = unsafe { memmap2::Mmap::map(&file) }.ok()?;
            let blob = Blob::new(Arc::new(mapped));
            self.register_fonts(blob, None);
        }
        self.family_id(&family)
    }

    /// Creates a new collection with the given options.
    fn new(options: CollectionOptions) -> Self {
        let system = options.system_fonts.then(System::new);
        let shared = options.shared.then(|| Arc::new(Shared::default()));
        Self {
            system,
            data: CommonData::default(),
            shared,
            shared_version: 0,
            fallback_cache: FallbackCache::default(),
            #[cfg(all(feature = "system", target_vendor = "apple"))]
            platform_files: hashbrown::HashSet::new(),
        }
    }

    #[cfg(feature = "std")]
    fn make_shared(&mut self) {
        if self.shared.is_none() {
            self.shared = Some(Arc::new(Shared {
                data: Mutex::new(self.data.clone()),
                version: AtomicCounter::new(self.shared_version),
            }));
        }
    }

    /// Load system fonts. If system fonts are already loaded then they will be reloaded.
    fn load_system_fonts(&mut self) {
        self.system = Some(System::new());
    }

    /// Returns an iterator over all available family names in the collection.
    ///
    /// This includes both system and registered fonts.
    fn family_names(&mut self) -> impl Iterator<Item = &str> + '_ + Clone {
        self.sync_shared();
        FamilyNames {
            ours: self.data.family_names.iter(),
            system: self.system.as_ref().map(|sys| sys.family_names.iter()),
        }
        .map(|name| name.name())
    }

    /// Returns an iterator over all available family identifiers in the collection.
    ///
    /// This includes both system and registered fonts.
    fn family_ids(&mut self) -> impl Iterator<Item = FamilyId> + '_ + Clone {
        self.sync_shared();
        self.data.family_names.ids().chain(
            self.system
                .as_ref()
                .map(|sys| sys.family_names.ids())
                .into_iter()
                .flatten(),
        )
    }

    /// Returns the family identifier for the given family name.
    fn family_id(&mut self, name: &str) -> Option<FamilyId> {
        self.sync_shared();
        self.data
            .family_names
            .get(name)
            .or_else(|| {
                self.system
                    .as_ref()
                    .and_then(|sys| sys.family_names.get(name))
            })
            .map(|n| n.id())
    }

    /// WAFTMAIL: the family a CSS `font-family` name selects, matched as the platform's WebView
    /// does (WebKit's `FontCache::fontForFamily` on macOS):
    ///
    /// 1. the family with that name (registered web fonts first), except that system families
    ///    whose name starts with a dot (".SF NS", ".PingFang SC") are hidden from pages;
    /// 2. on macOS, the family of the face with that PostScript or full name
    ///    (`PingFangSC-Regular`, `Helvetica Bold`; case-insensitive), as CoreText matches them;
    /// 3. WebKit's alternate names: Windows Chinese fonts to their Mac counterparts (微软雅黑 to
    ///    PingFang SC, 宋体 to Songti SC, ...) and Arial / Helvetica, Times / Times New Roman,
    ///    Courier / Courier New to each other.
    ///
    /// The face a PostScript or full name names is not selected yet, only its family: the
    /// weight and style still come from the style.
    fn css_family_id(&mut self, name: &str) -> Option<FamilyId> {
        self.sync_shared();
        enum Found {
            Family(FamilyId),
            Face(crate::scan::FaceName),
        }
        let find = |this: &Self, name: &str| -> Option<Found> {
            if let Some(family) = this.data.family_names.get(name) {
                return Some(Found::Family(family.id()));
            }
            let system = this.system.as_ref()?;
            if cfg!(target_vendor = "apple") && name.starts_with('.') {
                return None;
            }
            if let Some(family) = system.family_names.get(name) {
                // CoreText matches a family by its own name, not by the other languages'
                // names in the font (WebKit on a Chinese macOS 27 doesn't take 苹方-简 for
                // PingFang SC, nor 冬青黑体简体中文 for Hiragino Sans GB).
                // (An alias's entry has the alias as its name: compare with the family's.)
                // Some localized names it does know (宋体-简 for Songti SC): ask it.
                let own = system.family_names.get_by_id(family.id());
                #[cfg(target_vendor = "apple")]
                let known = own.is_none_or(|own| {
                    crate::family_name_eq(own.name(), name)
                        || crate::backend::coretext_family_name(name)
                            .is_some_and(|found| crate::family_name_eq(own.name(), &found))
                });
                #[cfg(not(target_vendor = "apple"))]
                let known = true;
                if known {
                    return Some(Found::Family(family.id()));
                }
            }
            let lower = name.to_lowercase();
            if let Some(face) = system.face_names.get(&lower) {
                return Some(Found::Face(*face));
            }
            // CoreText also knows PingFang's faces as "PingFang-SC-Regular" (no name record
            // has it, but WebKit draws PingFang SC for it).
            let rest = lower.strip_prefix("pingfang-")?;
            let (region, weight) = rest.split_once('-')?;
            let face = system.face_names.get(&alloc::format!("pingfang{region}-{weight}"))?;
            Some(Found::Face(*face))
        };
        let found = find(self, name).or_else(|| {
            let alternate = crate::webkit_alternate_family_name(name)?;
            find(self, alternate)
        })?;
        match found {
            Found::Family(id) => Some(id),
            Found::Face(face) => Some(self.face_family(name, face).unwrap_or(face.family)),
        }
    }

    /// WAFTMAIL: a family of its own for the face a PostScript or full name names, registered
    /// under that name, so that the face is used whatever the style's weight asks for (WebKit
    /// draws `PingFangSC-Semibold` semibold in normal-weight text). A variable font's named
    /// instance keeps its `wght`.
    fn face_family(&mut self, name: &str, face: crate::scan::FaceName) -> Option<FamilyId> {
        let family = self.family(face.family)?;
        let font = family
            .fonts()
            .iter()
            .find(|font| font.source().id == face.source && font.index() == face.index)?
            .clone();
        let font = match face.weight {
            Some(weight) => font.with_pinned_weight(weight),
            None => font,
        };
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            let id = shared.data.lock().unwrap().add_family(name, font);
            shared.bump_version();
            self.sync_shared();
            return Some(id);
        }
        Some(self.data.add_family(name, font))
    }

    /// Returns the family name for the given family identifier.
    fn family_name(&mut self, id: FamilyId) -> Option<&str> {
        self.sync_shared();
        self.data
            .family_names
            .get_by_id(id)
            .or_else(|| {
                self.system
                    .as_ref()
                    .and_then(|sys| sys.family_names.get_by_id(id))
            })
            .map(|name| name.name())
    }

    /// Returns the family object for the given family identifier.
    fn family(&mut self, id: FamilyId) -> Option<FamilyInfo> {
        self.sync_shared();
        if let Some(family) = self.data.families.get(&id) {
            family.as_ref().cloned()
        } else {
            #[cfg(feature = "system")]
            if let Some(system) = &self.system {
                let family = system.fonts.lock().unwrap().family(id);
                // WAFTMAIL: match system fonts by the CSS weights CoreText gives them, as
                // WebKit does (PingFang SC Regular is a 400 there, 500 in its OS/2 table).
                #[cfg(target_vendor = "apple")]
                let family = family.map(coretext_weights);
                self.data.families.insert(id, family.clone());
                family
            } else {
                None
            }
            #[cfg(not(feature = "system"))]
            {
                None
            }
        }
    }

    /// Returns the family object for the given name.
    fn family_by_name(&mut self, name: &str) -> Option<FamilyInfo> {
        if let Some(id) = self.family_id(name) {
            self.family(id)
        } else {
            None
        }
    }

    /// Returns an iterator over the family identifiers for the given
    /// generic family.
    fn generic_families(
        &mut self,
        family: GenericFamily,
    ) -> impl Iterator<Item = FamilyId> + '_ + Clone {
        self.sync_shared();
        GenericFamilies {
            ours: self.data.generic_families.get(family).iter().copied(),
            system: self
                .system
                .as_ref()
                .map(|sys| sys.generic_families.get(family).iter().copied()),
        }
    }

    /// Replaces the set of family identifiers associated with the given generic
    /// family.
    fn set_generic_families(
        &mut self,
        generic: GenericFamily,
        families: impl Iterator<Item = FamilyId>,
    ) {
        self.sync_shared();
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            shared
                .data
                .lock()
                .unwrap()
                .generic_families
                .set(generic, families);
            shared.bump_version();
        } else {
            self.data.generic_families.set(generic, families);
        }
        #[cfg(not(feature = "std"))]
        self.data.generic_families.set(generic, families);
    }

    /// Appends the set of family identifiers to the given generic family.
    fn append_generic_families(
        &mut self,
        generic: GenericFamily,
        families: impl Iterator<Item = FamilyId>,
    ) {
        self.sync_shared();
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            shared
                .data
                .lock()
                .unwrap()
                .generic_families
                .append(generic, families);
            shared.bump_version();
        } else {
            self.data.generic_families.append(generic, families);
        }
        #[cfg(not(feature = "std"))]
        self.data.generic_families.append(generic, families);
    }

    /// Returns an iterator over the fallback families for the given
    /// key.
    fn fallback_families(
        &mut self,
        key: impl Into<FallbackKey>,
    ) -> impl Iterator<Item = FamilyId> + '_ + Clone {
        let selector = key.into();
        let script = selector.script();
        let lang_key = selector.locale();
        // Sync the collection and resets the fallback cache if another handle changed the shared
        // data.
        self.sync_shared();
        if self.fallback_cache.script != Some(script) || self.fallback_cache.language != lang_key {
            self.fallback_cache.reset();
            #[cfg(feature = "system")]
            if let Some(families) = self.data.fallbacks.get(selector) {
                self.fallback_cache.set(script, lang_key, families);
            } else if let Some(system) = self.system.as_ref() {
                let family = system.fonts.lock().unwrap().fallback(selector);
                self.data.fallbacks.set(selector, family.into_iter());
                self.fallback_cache.set(script, lang_key, family.as_slice());
            }
            #[cfg(not(feature = "system"))]
            if let Some(families) = self.data.fallbacks.get(selector) {
                self.fallback_cache.set(script, lang_key, families);
            }
        }
        self.fallback_cache.families.iter().copied()
    }

    /// Replaces the set of family identifiers associated with the fallback
    /// key.
    fn set_fallbacks(
        &mut self,
        key: impl Into<FallbackKey>,
        families: impl Iterator<Item = FamilyId>,
    ) -> bool {
        self.sync_shared();
        self.fallback_cache.reset();
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            let result = shared.data.lock().unwrap().fallbacks.set(key, families);
            shared.bump_version();
            result
        } else {
            self.data.fallbacks.set(key, families)
        }
        #[cfg(not(feature = "std"))]
        self.data.fallbacks.set(key, families)
    }

    /// Appends the set of family identifiers to the given fallback key.
    fn append_fallbacks(
        &mut self,
        key: impl Into<FallbackKey>,
        families: impl Iterator<Item = FamilyId>,
    ) -> bool {
        self.sync_shared();
        self.fallback_cache.reset();
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            let result = shared.data.lock().unwrap().fallbacks.append(key, families);
            shared.bump_version();
            result
        } else {
            self.data.fallbacks.append(key, families)
        }
        #[cfg(not(feature = "std"))]
        self.data.fallbacks.append(key, families)
    }

    /// Loads all fonts that exist in the specified directory(s)
    #[cfg(feature = "std")]
    fn load_fonts_from_paths(&mut self, paths: impl IntoIterator<Item = impl AsRef<Path>>) {
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            shared.data.lock().unwrap().load_fonts_from_paths(paths);
            shared.bump_version();
        } else {
            self.data.load_fonts_from_paths(paths);
        }
        #[cfg(not(feature = "std"))]
        self.data.register_fonts(paths)
    }

    /// Registers all fonts that exist in the given data.
    ///
    /// Returns a list of pairs each containing the family identifier and fonts
    /// added to that family.
    fn register_fonts(
        &mut self,
        data: Blob<u8>,
        info_override: Option<FontInfoOverride<'_>>,
    ) -> Vec<(FamilyId, Vec<FontInfo>)> {
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            let result = shared
                .data
                .lock()
                .unwrap()
                .register_fonts(data, info_override);
            shared.bump_version();
            result
        } else {
            self.data.register_fonts(data, info_override)
        }
        #[cfg(not(feature = "std"))]
        self.data.register_fonts(data, info_override)
    }

    /// Unregisters the font with the given attributes from the given family.
    ///
    /// Returns true if a font was removed from the family, false otherwise.
    fn unregister_font(
        &mut self,
        family: FamilyId,
        width: FontWidth,
        style: FontStyle,
        weight: FontWeight,
    ) -> bool {
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            let result = shared
                .data
                .lock()
                .unwrap()
                .unregister_font(family, width, style, weight);
            shared.bump_version();
            result.is_some()
        } else {
            self.data
                .unregister_font(family, width, style, weight)
                .is_some()
        }
        #[cfg(not(feature = "std"))]
        self.data
            .unregister_font(family, width, style, weight)
            .is_some()
    }

    /// Clears this collection. Un-registers all fonts previously registered via
    /// [`Self::register_fonts`], and unsets all previously-set generic families
    /// and fallbacks. This will not remove any system fonts.
    fn clear(&mut self) {
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            shared.data.lock().unwrap().clear();
            shared.bump_version();
        }
        self.data.clear();
        self.fallback_cache.reset();
    }

    fn sync_shared(&mut self) {
        #[cfg(feature = "std")]
        if let Some(shared) = &self.shared {
            let version = shared.version.load(Ordering::Acquire);
            if self.shared_version != version {
                // This is an ugly deep copy, but the assumption is that
                // modifications to font collections are fairly rare.
                // If this becomes a problem, do more fine grained tracking
                // of changes.
                self.data = shared.data.lock().unwrap().clone();
                self.shared_version = version;
                self.fallback_cache.reset();
            }
        }
    }
}

#[derive(Clone)]
struct FamilyNames<I> {
    ours: I,
    system: Option<I>,
}

impl<'a, I> Iterator for FamilyNames<I>
where
    I: Iterator<Item = &'a FamilyName> + 'a,
{
    type Item = &'a FamilyName;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(ours) = self.ours.next() {
            return Some(ours);
        }
        self.system.as_mut()?.next()
    }
}

#[derive(Clone)]
struct GenericFamilies<I> {
    ours: I,
    system: Option<I>,
}

impl<I> Iterator for GenericFamilies<I>
where
    I: Iterator<Item = FamilyId>,
{
    type Item = FamilyId;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(ours) = self.ours.next() {
            return Some(ours);
        }
        self.system.as_mut()?.next()
    }
}

#[derive(Clone, Default)]
struct FallbackCache {
    script: Option<Script>,
    language: Option<Language>,
    families: Vec<FamilyId>,
}

impl FallbackCache {
    fn reset(&mut self) {
        self.script = None;
        self.language = None;
        self.families.clear();
    }

    fn set(&mut self, script: Script, language: Option<Language>, families: &[FamilyId]) {
        self.script = Some(script);
        self.language = language;
        self.families.clear();
        self.families.extend_from_slice(families);
    }
}

/// Data taken from the system font collection.
#[derive(Clone)]
struct System {
    #[cfg(feature = "system")]
    fonts: Arc<Mutex<SystemFonts>>,
    family_names: Arc<FamilyNameMap>,
    generic_families: Arc<GenericFamilyMap>,
    /// WAFTMAIL: the families of face (PostScript and full) names, lower-cased; macOS only.
    face_names: Arc<HashMap<String, crate::scan::FaceName>>,
}

impl System {
    fn new() -> Self {
        let fonts = SystemFonts::new();
        let family_names = fonts.name_map.clone();
        let generic_families = fonts.generic_families.clone();
        #[cfg(all(feature = "system", target_vendor = "apple"))]
        let face_names = fonts.face_names.clone();
        #[cfg(not(all(feature = "system", target_vendor = "apple")))]
        let face_names = Arc::default();
        #[cfg(feature = "system")]
        let fonts = Arc::new(Mutex::new(fonts));
        Self {
            #[cfg(feature = "system")]
            fonts,
            family_names,
            generic_families,
            face_names,
        }
    }
}

/// Common data for base and shared collections.
#[derive(Clone, Default)]
struct CommonData {
    family_names: FamilyNameMap,
    families: FamilyMap,
    generic_families: GenericFamilyMap,
    fallbacks: FallbackMap,
}

impl CommonData {
    /// WAFTMAIL: registers a family of one font under `name`.
    fn add_family(&mut self, name: &str, font: FontInfo) -> FamilyId {
        let name = self.family_names.get_or_insert(name);
        let id = name.id();
        self.families.insert(id, Some(FamilyInfo::new(name, [font])));
        id
    }

    #[cfg(feature = "std")]
    fn load_fonts_from_paths(&mut self, paths: impl IntoIterator<Item = impl AsRef<Path>>) {
        let mut families: HashMap<FamilyId, (FamilyName, Vec<FontInfo>)> = HashMap::default();
        let mut scratch_family_name = String::default();
        crate::scan::scan_paths(paths, 16, |scanned_font| {
            let source = SourceInfo {
                id: SourceId::new(),
                kind: SourceKind::Path(Arc::from(scanned_font.path.unwrap())),
            };

            // `scan_paths` invokes this callback once per face (each face of a
            // collection is reported separately), so register exactly this font.
            // Re-scanning the file here would register duplicate faces.
            families.clear();
            self.register_scanned_font(
                scanned_font,
                &source,
                None,
                &mut scratch_family_name,
                &mut families,
            );
            self.merge_families(&families);
        });
    }

    fn register_fonts(
        &mut self,
        data: Blob<u8>,
        info_override: Option<FontInfoOverride<'_>>,
    ) -> Vec<(FamilyId, Vec<FontInfo>)> {
        let mut families: HashMap<FamilyId, (FamilyName, Vec<FontInfo>)> = HashMap::default();
        let mut scratch_family_name = String::default();

        let source = SourceInfo {
            id: SourceId::new(),
            kind: SourceKind::Memory(data.clone()),
        };

        super::scan::scan_memory(data.as_ref(), |scanned_font| {
            self.register_scanned_font(
                scanned_font,
                &source,
                info_override,
                &mut scratch_family_name,
                &mut families,
            );
        });

        self.merge_families(&families);

        families
            .into_iter()
            .map(|(id, (_, fonts))| (id, fonts))
            .collect()
    }

    fn register_scanned_font(
        &mut self,
        scanned_font: &crate::scan::ScannedFont<'_>,
        source: &SourceInfo,
        info_override: Option<FontInfoOverride<'_>>,
        scratch_family_name: &mut String,
        families: &mut HashMap<FamilyId, (FamilyName, Vec<FontInfo>)>,
    ) {
        scratch_family_name.clear();

        let family_name =
            if let Some(override_family_name) = info_override.and_then(|o| o.family_name) {
                override_family_name
            } else {
                let family_chars = scanned_font
                    .english_or_first_name(NameId::TYPOGRAPHIC_FAMILY_NAME)
                    .or_else(|| scanned_font.english_or_first_name(NameId::FAMILY_NAME))
                    .map(|name| name.chars());
                let Some(family_chars) = family_chars else {
                    return;
                };
                scratch_family_name.extend(family_chars);

                #[allow(clippy::needless_borrow)] // false positive
                &scratch_family_name
            };

        if family_name.is_empty() {
            return;
        }

        let Some(mut font) =
            FontInfo::from_font_ref(&scanned_font.font, source.clone(), scanned_font.index)
        else {
            return;
        };

        if let Some(info_override) = info_override.as_ref() {
            font.apply_override(info_override);
        }

        let name = self.family_names.get_or_insert(family_name);
        families
            .entry(name.id())
            .or_insert_with(|| (name, Vec::default()))
            .1
            .push(font);
    }

    fn merge_families(&mut self, families: &HashMap<FamilyId, (FamilyName, Vec<FontInfo>)>) {
        for (id, (name, fonts)) in families.iter() {
            if let Some(Some(family)) = self.families.get_mut(id) {
                let new_fonts = fonts.iter().chain(family.fonts()).cloned();
                *family = FamilyInfo::new(name.clone(), new_fonts);
            } else {
                let family = FamilyInfo::new(name.clone(), fonts.iter().cloned());
                self.families.insert(*id, Some(family));
            }
        }
    }

    fn unregister_font(
        &mut self,
        family: FamilyId,
        width: FontWidth,
        style: FontStyle,
        weight: FontWeight,
    ) -> Option<()> {
        let family_name = self.family_names.get_by_id(family)?;
        let family = self.families.get_mut(&family)?.as_mut()?;

        let new_fonts = family
            .fonts()
            .iter()
            .filter(|f| f.width() != width || f.style() != style || f.weight() != weight)
            .cloned();
        *family = FamilyInfo::new(family_name.clone(), new_fonts);

        Some(())
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Synchronized shared collection data.
#[derive(Default)]
struct Shared {
    #[allow(unused)]
    version: AtomicCounter,
    #[cfg(feature = "std")]
    #[allow(unused)]
    data: Mutex<CommonData>,
}

impl Shared {
    #[cfg(feature = "std")]
    fn bump_version(&self) {
        self.version.fetch_add(1, Ordering::Release);
    }
}

#[test]
#[cfg(all(
    feature = "std",
    any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
        target_os = "macos",
        target_os = "windows"
    )
))]
fn make_shared_matches_local() {
    use crate::{Collection, CollectionOptions};

    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: false,
    });

    let font_dirs: Vec<std::path::PathBuf> = [
        #[cfg(target_os = "macos")]
        "/Library/Fonts",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts",
        #[cfg(any(target_os = "freebsd", target_os = "openbsd", target_os = "dragonfly"))]
        "/usr/local/share/fonts",
        #[cfg(target_os = "netbsd")]
        "/usr/pkg/share/fonts",
        #[cfg(target_os = "windows")]
        "C:\\Windows\\Fonts",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .filter(|p| p.is_dir())
    .collect();

    if font_dirs.is_empty() {
        return;
    }

    collection.load_fonts_from_paths(&font_dirs);

    let names_before: Vec<String> = collection.family_names().map(String::from).collect();

    collection.make_shared();

    let names_after: Vec<String> = collection.family_names().map(String::from).collect();

    assert_eq!(names_before.len(), names_after.len());
}

// Regression test for https://github.com/linebender/parley/issues/683: loading
// fonts from a directory used to register the same face several times because a
// shared accumulator was never cleared and every callback re-scanned the whole
// file. Each face should appear exactly once, identified by its source and index.
#[test]
#[cfg(all(
    feature = "std",
    any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
        target_os = "macos",
        target_os = "windows"
    )
))]
fn load_fonts_from_paths_registers_each_face_once() {
    use crate::{Collection, CollectionOptions};
    use std::collections::HashSet;

    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: false,
    });

    let font_dirs: Vec<std::path::PathBuf> = [
        #[cfg(target_os = "macos")]
        "/Library/Fonts",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts",
        #[cfg(any(target_os = "freebsd", target_os = "openbsd", target_os = "dragonfly"))]
        "/usr/local/share/fonts",
        #[cfg(target_os = "netbsd")]
        "/usr/pkg/share/fonts",
        #[cfg(target_os = "windows")]
        "C:\\Windows\\Fonts",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .filter(|p| p.is_dir())
    .collect();

    if font_dirs.is_empty() {
        return;
    }

    collection.load_fonts_from_paths(&font_dirs);

    let family_ids: Vec<_> = collection.family_ids().collect();
    for id in family_ids {
        let Some(family) = collection.family(id) else {
            continue;
        };
        let mut seen = HashSet::new();
        for font in family.fonts() {
            let face = (font.source().id(), font.index());
            assert!(
                seen.insert(face),
                "family {:?} contains a duplicate face {face:?}",
                collection.family_name(id),
            );
        }
    }
}

#[test]
fn clear_empties_fallbacks() {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: false,
    });
    let latin = Script::from_bytes(*b"Latn");
    collection.set_fallbacks(latin, core::iter::once(FamilyId::new()));
    // This read fills the cache.
    assert_eq!(collection.fallback_families(latin).count(), 1);

    collection.clear();
    assert_eq!(collection.fallback_families(latin).count(), 0);
}

/// WAFTMAIL: the weights CoreText gives `font`: (CSS weight, weight trait), see
/// `backend::coretext_face_weights`. Cached per face: by file and index for installed fonts,
/// whose blob is loaded again (with a new id) for every document's font context, so a cache by
/// blob id would grow with every mail opened; by blob for fonts in memory, capped.
#[cfg(all(feature = "system", target_vendor = "apple"))]
pub(crate) fn coretext_face_weights(font: &FontInfo) -> Option<(Option<f32>, Option<f32>)> {
    use read_fonts::TableProvider;
    use std::collections::HashMap as StdHashMap;
    type Weights = Option<(Option<f32>, Option<f32>)>;
    #[derive(Clone, PartialEq, Eq, Hash)]
    enum Key {
        File(Arc<Path>, u32),
        Blob(u64, u32),
    }
    const MAX_BLOBS: usize = 1024;
    std::thread_local! {
        static WEIGHTS: core::cell::RefCell<(StdHashMap<Key, Weights>, usize)> =
            core::cell::RefCell::new((StdHashMap::new(), 0));
    }
    let file_key = match &font.source().kind {
        SourceKind::Path(path) => Some(Key::File(path.clone(), font.index())),
        SourceKind::Memory(_) => None,
    };
    if let Some(key) = &file_key {
        if let Some(weights) = WEIGHTS.with(|cache| cache.borrow().0.get(key).copied()) {
            return weights;
        }
    }
    let blob = font.load(None)?;
    let key = file_key.unwrap_or(Key::Blob(blob.id(), font.index()));
    if let Some(weights) = WEIGHTS.with(|cache| cache.borrow().0.get(&key).copied()) {
        return weights;
    }
    let weights = (|| {
        let face = read_fonts::FontRef::from_index(blob.as_ref(), font.index()).ok()?;
        let name = face.name().ok()?;
        let postscript: String = name
            .name_record()
            .iter()
            .find(|record| record.name_id() == NameId::POSTSCRIPT_NAME)
            .and_then(|record| record.string(name.string_data()).ok())?
            .chars()
            .collect();
        crate::backend::coretext_face_weights(&postscript)
    })();
    WEIGHTS.with(|cache| {
        let (map, blobs) = &mut *cache.borrow_mut();
        if matches!(key, Key::Blob(..)) {
            if *blobs >= MAX_BLOBS {
                map.retain(|key, _| matches!(key, Key::File(..)));
                *blobs = 0;
            }
            *blobs += 1;
        }
        map.insert(key, weights);
    });
    weights
}

/// WAFTMAIL: `family` with the CSS weights CoreText gives its fonts, which WebKit matches
/// faces by (see `backend::coretext_face_weights`).
#[cfg(all(feature = "system", target_vendor = "apple"))]
fn coretext_weights(family: FamilyInfo) -> FamilyInfo {
    let changed: Vec<Option<f32>> = family
        .fonts()
        .iter()
        .map(|font| {
            coretext_face_weights(font)
                .and_then(|(css, _)| css)
                .filter(|w| (w - font.weight().value()).abs() > 0.5)
        })
        .collect();
    if changed.iter().all(Option::is_none) {
        return family;
    }
    let fonts: Vec<FontInfo> = family
        .fonts()
        .iter()
        .zip(changed)
        .map(|(font, weight)| match weight {
            Some(weight) => font.clone().with_weight(weight),
            None => font.clone(),
        })
        .collect();
    FamilyInfo::new(FamilyName::from_parts(family.id(), family.name()), fonts)
}
