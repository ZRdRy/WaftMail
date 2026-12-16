//! WAFTMAIL: pixels a [`RenderImage`](crate::RenderImage) shares with whoever decoded them,
//! instead of a BGRA copy of its own.
//!
//! The mail reader's pictures are decoded once, by the layout engine (Blitz), into RGBA kept
//! for as long as the body is shown. Upstream a `RenderImage` owns BGRA frames, so every
//! picture was held twice on the CPU (plus the GPU's copy in the sprite atlas). A shared image
//! keeps a reference to the decoder's bytes and converts them only while they are uploaded to
//! the atlas, into a buffer dropped right after (again if the atlas evicted the tile and it
//! is drawn later).

use std::borrow::Cow;
use std::sync::Arc;

/// Pixels owned elsewhere: `width × height`, four bytes each, rows packed.
#[derive(Clone)]
pub struct SharedPixels {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
    pub(crate) order: ChannelOrder,
    pub(crate) premultiplied: bool,
}

/// The order of a shared image's colour channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelOrder {
    /// Red, green, blue, alpha.
    Rgba,
    /// Blue, green, red, alpha (what the atlas takes).
    Bgra,
}

impl SharedPixels {
    /// `None` when `bytes` doesn't hold `width × height` pixels.
    pub fn new(
        width: u32,
        height: u32,
        bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
        order: ChannelOrder,
        premultiplied: bool,
    ) -> Option<Self> {
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        ((*bytes).as_ref().len() == len).then_some(SharedPixels { width, height, bytes, order, premultiplied })
    }

    /// What the atlas takes: straight-alpha BGRA. Borrowed when the pixels already are.
    pub(crate) fn atlas_bytes(&self) -> Cow<'_, [u8]> {
        let bytes = (*self.bytes).as_ref();
        if self.order == ChannelOrder::Bgra && !self.premultiplied {
            return Cow::Borrowed(bytes);
        }
        let mut out = bytes.to_vec();
        for p in out.chunks_exact_mut(4) {
            if self.order == ChannelOrder::Rgba {
                p.swap(0, 2);
            }
            if self.premultiplied {
                let a = p[3] as u32;
                if a > 0 && a < 255 {
                    for c in &mut p[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_is_converted_for_the_atlas_and_bgra_is_not_copied() {
        let rgba: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(vec![10u8, 20, 30, 255, 1, 2, 3, 0]);
        let shared = SharedPixels::new(2, 1, rgba.clone(), ChannelOrder::Rgba, false).unwrap();
        assert_eq!(&*shared.atlas_bytes(), &[30, 20, 10, 255, 3, 2, 1, 0]);
        let bgra = SharedPixels::new(2, 1, rgba, ChannelOrder::Bgra, false).unwrap();
        assert!(matches!(bgra.atlas_bytes(), Cow::Borrowed(_)));
    }

    #[test]
    fn premultiplied_alpha_is_undone() {
        let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(vec![50u8, 100, 0, 128]);
        let shared = SharedPixels::new(1, 1, bytes, ChannelOrder::Rgba, true).unwrap();
        // 50/128 and 100/128 of full intensity: 100 and 199, channels swapped.
        assert_eq!(&*shared.atlas_bytes(), &[0, 199, 100, 128]);
    }

    #[test]
    fn the_size_must_match_the_bytes() {
        let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(vec![0u8; 12]);
        assert!(SharedPixels::new(2, 2, bytes.clone(), ChannelOrder::Rgba, false).is_none());
        assert!(SharedPixels::new(3, 1, bytes, ChannelOrder::Rgba, false).is_some());
    }
}
