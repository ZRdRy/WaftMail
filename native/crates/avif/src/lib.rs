//! AVIF still pictures as straight-alpha RGBA, for the reader's image preview: WebKit (ImageIO
//! on macOS, WebKitGTK) and WebView2 show an AVIF attachment's preview, and GPUI's decoders
//! don't read AVIF.
//!
//! [`decode`] reads the container's primary item (a grid's tiles, put together) and its alpha
//! item, decodes them with rav1d (the dav1d decoder in Rust) and converts YCbCr to RGB with the
//! range from the AV1 sequence header and the matrix from the `colr` box when it names one
//! (else the sequence header's; BT.601 when neither does), as libavif does. Then the `clap`
//! crop, the `irot` rotation and the `imir` mirror, in that order (HEIF's, as browsers apply
//! them). Left out: ICC profiles (the picture is taken as sRGB), animations (the first frame is
//! not picked out; a sequence is refused) and a grid with transparency.
//!
//! rav1d can abort the process on a damaged file (see [`child`]): a program decoding files it
//! didn't make calls [`decode_in_child`], not [`decode`].

mod child;
#[cfg(target_os = "macos")]
mod chroma;
pub use child::{decode_in_child, serve, CHILD_ARG, MAX_FILE, TIME_LIMIT};

use std::fmt;
use std::mem::MaybeUninit;
use std::ptr::NonNull;

use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{DAV1D_CHR_VERTICAL, DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture, dav1d_open, dav1d_picture_unref,
    dav1d_send_data,
};
use yuv::{YuvGrayImage, YuvPlanarImage, YuvRange, YuvStandardMatrix};
use zenavif_parse::{AvifParser, CleanAperture, ColorInformation};

/// The most pixels a picture may have (64 Mpx, 256 MiB as RGBA); larger ones are refused
/// before they are decoded.
pub const MAX_PIXELS: u32 = 8192 * 8192;

/// A decoded picture: `width × height` pixels, row by row, red, green, blue and alpha (not
/// premultiplied).
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Not an AVIF file, or a damaged one.
    Container(String),
    /// The AV1 decoder's error code (a negative errno).
    Decode(i32),
    /// A valid picture of a kind this crate doesn't decode.
    Unsupported(&'static str),
    /// [`decode_in_child`]: the child failed (its error, or why there was none).
    Child(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Container(e) => write!(f, "AVIF container: {e}"),
            Error::Decode(code) => write!(f, "AV1 decoder error {code}"),
            Error::Unsupported(what) => write!(f, "AVIF: {what} is not supported"),
            Error::Child(why) => write!(f, "AVIF decoding process: {why}"),
        }
    }
}

impl std::error::Error for Error {}

fn container<E: fmt::Display>(e: E) -> Error {
    Error::Container(e.to_string())
}

/// Whether `bytes` start as an AVIF file does (`ftyp` with the `avif` or `avis` brand), as the
/// desktop's `raster_preview` tells one.
pub fn is_avif(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp") && matches!(bytes.get(8..12), Some(b"avif" | b"avis"))
}

/// Decodes an AVIF still picture, in this process. A damaged file can abort the process
/// (rav1d's panics can't unwind out of it); see [`decode_in_child`].
pub fn decode(bytes: &[u8]) -> Result<Picture, Error> {
    let avif = AvifParser::from_bytes(bytes).map_err(container)?;
    let matrix = match avif.nclx_color_info() {
        // 2: unspecified.
        Some(ColorInformation::Nclx { matrix_coefficients, .. }) if *matrix_coefficients != 2 => Some(*matrix_coefficients),
        _ => None,
    };
    let mut av1 = Av1::new()?;
    let mut picture = match avif.grid_config() {
        None => {
            let mut picture = to_rgba(av1.decode(&avif.primary_data().map_err(container)?)?, matrix)?;
            if let Some(alpha) = avif.alpha_data() {
                let alpha = alpha.map_err(container)?;
                add_alpha(&mut picture, av1.decode(&alpha)?, avif.premultiplied_alpha())?;
            }
            picture
        }
        Some(grid) => {
            if avif.has_alpha_aux_items() {
                return Err(Error::Unsupported("a tiled picture with transparency"));
            }
            let (rows, columns) = (grid.rows as usize, grid.columns as usize);
            if avif.grid_tile_count() != rows * columns || rows == 0 || columns == 0 {
                return Err(Error::Container("the grid's tiles don't fill it".into()));
            }
            let mut tiles = Vec::with_capacity(rows * columns);
            for index in 0..rows * columns {
                tiles.push(to_rgba(av1.decode(&avif.tile_data(index).map_err(container)?)?, matrix)?);
            }
            assemble(&tiles, rows, columns, grid.output_width, grid.output_height)?
        }
    };
    if let Some(aperture) = avif.clean_aperture() {
        if let Some((x, y, w, h)) = crop_rect(aperture, picture.width, picture.height) {
            picture = crop(&picture, x, y, w, h);
        }
    }
    if let Some(rotation) = avif.rotation() {
        picture = rotate(&picture, rotation.angle);
    }
    if let Some(mirror) = avif.mirror() {
        picture = flip(&picture, mirror.axis);
    }
    Ok(picture)
}

/// A rav1d decoder and the last picture it gave, both released when dropped.
struct Av1 {
    context: Option<Dav1dContext>,
    picture: Option<Dav1dPicture>,
}

impl Av1 {
    fn new() -> Result<Av1, Error> {
        // SAFETY: the settings are filled in by `dav1d_default_settings` before they are read,
        // and `dav1d_open` writes the context only on success.
        unsafe {
            let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
            dav1d_default_settings(NonNull::from(&mut settings).cast());
            let settings = settings.assume_init_mut();
            // One picture, decoded on the caller's thread (no worker threads for a preview).
            settings.n_threads = 1;
            settings.max_frame_delay = 1;
            settings.apply_grain = 1;
            // As libavif: only the highest spatial layer, which is the picture.
            settings.all_layers = 0;
            settings.frame_size_limit = MAX_PIXELS;
            let mut context = None;
            let result = dav1d_open(Some(NonNull::from(&mut context)), Some(NonNull::from(settings)));
            if result.0 != 0 || context.is_none() {
                return Err(Error::Decode(result.0));
            }
            Ok(Av1 { context, picture: None })
        }
    }

    /// Decodes one item (one temporal unit) and keeps its last picture.
    fn decode(&mut self, obus: &[u8]) -> Result<&Dav1dPicture, Error> {
        if obus.is_empty() {
            return Err(Error::Container("an empty item".into()));
        }
        let context = self.context;
        // SAFETY: `data` owns a buffer of `obus.len()` bytes from `dav1d_data_create`, filled
        // before it is sent and released with `dav1d_data_unref`; each picture taken is either
        // kept in `self.picture` (released on the next decode or on drop) or released here.
        unsafe {
            if let Some(mut old) = self.picture.take() {
                dav1d_picture_unref(Some(NonNull::from(&mut old)));
            }
            let mut data = Dav1dData::default();
            let buffer = dav1d_data_create(Some(NonNull::from(&mut data)), obus.len());
            if buffer.is_null() {
                return Err(Error::Decode(-12));
            }
            std::ptr::copy_nonoverlapping(obus.as_ptr(), buffer, obus.len());
            let mut last: Option<Dav1dPicture> = None;
            let take = |last: &mut Option<Dav1dPicture>| -> bool {
                let mut picture = Dav1dPicture::default();
                if dav1d_get_picture(context, Some(NonNull::from(&mut picture))).0 != 0 {
                    return false;
                }
                if let Some(mut previous) = last.replace(picture) {
                    dav1d_picture_unref(Some(NonNull::from(&mut previous)));
                }
                true
            };
            loop {
                let sent = dav1d_send_data(context, Some(NonNull::from(&mut data)));
                if sent.0 == 0 {
                    break;
                }
                // EAGAIN: a picture must be taken first.
                if !take(&mut last) {
                    dav1d_data_unref(Some(NonNull::from(&mut data)));
                    if let Some(mut picture) = last {
                        dav1d_picture_unref(Some(NonNull::from(&mut picture)));
                    }
                    return Err(Error::Decode(sent.0));
                }
            }
            dav1d_data_unref(Some(NonNull::from(&mut data)));
            while take(&mut last) {}
            let picture = last.ok_or(Error::Container("the item has no picture".into()))?;
            Ok(self.picture.insert(picture))
        }
    }
}

impl Drop for Av1 {
    fn drop(&mut self) {
        // SAFETY: the picture and the context came from rav1d and are released once.
        unsafe {
            if let Some(mut picture) = self.picture.take() {
                dav1d_picture_unref(Some(NonNull::from(&mut picture)));
            }
            if self.context.is_some() {
                dav1d_close(Some(NonNull::from(&mut self.context)));
            }
        }
    }
}

/// One plane of a decoded picture, as samples, with its stride in samples.
///
/// # Safety
/// `T` must be the picture's sample type (`u8` at 8 bits, `u16` above).
unsafe fn plane<T>(picture: &Dav1dPicture, index: usize) -> Result<(&[T], usize), Error> {
    let (_, y_shift) = subsampling(picture, index);
    let rows = ((picture.p.h as usize) + y_shift) >> y_shift;
    let stride = picture.stride[(index != 0) as usize];
    let data = picture.data[index].ok_or(Error::Decode(-22))?;
    if stride <= 0 || rows == 0 {
        return Err(Error::Decode(-22));
    }
    let stride = stride as usize / std::mem::size_of::<T>();
    // SAFETY: rav1d allocates `stride × rows` samples for each plane.
    Ok((unsafe { std::slice::from_raw_parts(data.as_ptr() as *const T, stride * rows) }, stride))
}

/// How a plane is subsampled (horizontal and vertical shifts).
fn subsampling(picture: &Dav1dPicture, index: usize) -> (usize, usize) {
    if index == 0 {
        return (0, 0);
    }
    match picture.p.layout {
        DAV1D_PIXEL_LAYOUT_I420 => (1, 1),
        DAV1D_PIXEL_LAYOUT_I422 => (1, 0),
        _ => (0, 0),
    }
}

/// Where a subsampled chroma sample sits against the luma samples it covers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Siting {
    /// On the first luma sample across and down (AV1's "colocated").
    TopLeft,
    /// On the first luma sample across, halfway down (AV1's "vertical", MPEG-2's).
    Left,
    /// Halfway across and down.
    Center,
    /// Replicate each chroma sample over its luma block.
    Nearest,
}

impl Siting {
    /// The sequence header's `chroma_sample_position`, with a co-sited fallback.
    fn of(position: u32) -> Siting {
        if position == DAV1D_CHR_VERTICAL { Siting::Left } else { Siting::TopLeft }
    }
}

/// The two chroma samples around full-size position `i` along one axis, with their weights
/// and the weights' sum: on a co-sited axis the sample itself at even positions and the two
/// halves at odd ones; on a centred axis ¾ the nearer and ¼ the other. Edges repeat.
fn taps(i: usize, halved: bool, cosited: bool, len: usize) -> [(usize, u32); 2] {
    if !halved {
        return [(i, 4), (i, 0)];
    }
    let c = i >> 1;
    if cosited {
        if i & 1 == 0 { [(c, 4), (c, 0)] } else { [(c, 2), ((c + 1).min(len - 1), 2)] }
    } else {
        let other = if i & 1 == 0 { c.saturating_sub(1) } else { (c + 1).min(len - 1) };
        [(c, 3), (other, 1)]
    }
}

/// A chroma plane subsampled by `sx` / `sy` (1: halved) brought to `width × height`,
/// either by replication or by bilinear interpolation at the chosen sample positions.
fn upsample<T: Copy + Into<u32> + TryFrom<u32>>(plane: &[T], stride: usize, width: usize, height: usize, sx: usize, sy: usize, siting: Siting) -> Vec<T> {
    let (cw, ch) = ((width + sx) >> sx, (height + sy) >> sy);
    let at = |x: usize, y: usize| -> u32 { plane[y.min(ch - 1) * stride + x.min(cw - 1)].into() };
    let mut out = Vec::with_capacity(width * height);
    if siting == Siting::Nearest {
        for y in 0..height {
            let row = (y >> sy) * stride;
            out.extend((0..width).map(|x| plane[row + (x >> sx)]));
        }
        return out;
    }
    for y in 0..height {
        let down = taps(y, sy == 1, siting == Siting::TopLeft, ch);
        for x in 0..width {
            let across = taps(x, sx == 1, siting != Siting::Center, cw);
            // Weights in sixteenths.
            let mut value = 8;
            for (yy, a) in down {
                for (xx, b) in across {
                    value += a * b * at(xx, yy);
                }
            }
            out.push(T::try_from(value / 16).unwrap_or_else(|_| plane[0]));
        }
    }
    out
}

/// H.273's matrix coefficients, as browsers read them (unspecified and unknown ones as BT.601).
fn matrix(coefficients: u16) -> YuvStandardMatrix {
    match coefficients {
        1 => YuvStandardMatrix::Bt709,
        4 => YuvStandardMatrix::Fcc,
        7 => YuvStandardMatrix::Smpte240,
        9 | 10 => YuvStandardMatrix::Bt2020,
        _ => YuvStandardMatrix::Bt601,
    }
}

/// A decoded picture as RGBA, opaque.
fn to_rgba(picture: &Dav1dPicture, colr_matrix: Option<u16>) -> Result<Picture, Error> {
    let (width, height, bits) = (picture.p.w as u32, picture.p.h as u32, picture.p.bpc);
    if width == 0 || height == 0 {
        return Err(Error::Decode(-22));
    }
    // SAFETY: a decoded picture has its sequence header.
    let sequence = unsafe { picture.seq_hdr.ok_or(Error::Decode(-22))?.as_ref() };
    // The range from the sequence header (some files' `colr` box says otherwise, wrongly);
    // the matrix from `colr` when it names one.
    let range = if sequence.color_range != 0 { YuvRange::Full } else { YuvRange::Limited };
    let coefficients = colr_matrix.unwrap_or(sequence.mtrx as u16);
    let mut rgba = vec![255u8; width as usize * height as usize * 4];
    let stride = width * 4;
    let failed = |_| Error::Unsupported("this picture's colour format");
    // SAFETY: each plane is read with the sample type of its bit depth.
    unsafe {
        if picture.p.layout == DAV1D_PIXEL_LAYOUT_I400 {
            if bits == 8 {
                let (y, y_stride) = plane::<u8>(picture, 0)?;
                let gray = YuvGrayImage { y_plane: y, y_stride: y_stride as u32, width, height };
                yuv::yuv400_to_rgba(&gray, &mut rgba, stride, range, matrix(coefficients)).map_err(failed)?;
            } else {
                let (y, y_stride) = plane::<u16>(picture, 0)?;
                let max = ((1u32 << bits) - 1) as f32;
                let (low, span) = if range == YuvRange::Full { (0., max) } else { (16. * (max + 1.) / 256., 219. * (max + 1.) / 256.) };
                for row in 0..height as usize {
                    for column in 0..width as usize {
                        let v = y[row * y_stride + column] as f32;
                        let g = ((v - low) / span * 255.).round().clamp(0., 255.) as u8;
                        rgba[(row * width as usize + column) * 4..][..3].fill(g);
                    }
                }
            }
            return Ok(Picture { width, height, rgba });
        }
        let (sx, sy) = subsampling(picture, 1);
        let siting = Siting::of(sequence.chr);
        if (sx, sy) != (0, 0) && coefficients == 0 {
            return Err(Error::Unsupported("a subsampled picture with the identity matrix"));
        }
        if bits == 8 {
            // ImageIO's interpretation of unspecified 4:2:0 chroma differs
            // between systems. Only the built-in colour pattern reaches it.
            #[cfg(target_os = "macos")]
            let siting = if (sx, sy) == (1, 1) && sequence.chr == rav1d::include::dav1d::headers::DAV1D_CHR_UNKNOWN {
                chroma::system_siting().unwrap_or(siting)
            } else {
                siting
            };
            let ((y, ys), (u, us), (v, vs)) = (plane::<u8>(picture, 0)?, plane::<u8>(picture, 1)?, plane::<u8>(picture, 2)?);
            // Subsampled chroma brought to full size first (`upsample`), then 4:4:4.
            let (u_full, v_full);
            let ((u, us), (v, vs)) = if (sx, sy) == (0, 0) {
                ((u, us), (v, vs))
            } else {
                u_full = upsample(u, us, width as usize, height as usize, sx, sy, siting);
                v_full = upsample(v, vs, width as usize, height as usize, sx, sy, siting);
                ((&u_full[..], width as usize), (&v_full[..], width as usize))
            };
            let image = YuvPlanarImage { y_plane: y, y_stride: ys as u32, u_plane: u, u_stride: us as u32, v_plane: v, v_stride: vs as u32, width, height };
            match coefficients {
                // Identity (lossless pictures): the planes are G, B and R.
                0 => yuv::gbr_to_rgba(&image, &mut rgba, stride, range),
                c => yuv::yuv444_to_rgba(&image, &mut rgba, stride, range, matrix(c)),
            }
            .map_err(failed)?;
        } else {
            if coefficients == 0 {
                return Err(Error::Unsupported("a 10- or 12-bit picture with the identity matrix"));
            }
            let ((y, ys), (u, us), (v, vs)) = (plane::<u16>(picture, 0)?, plane::<u16>(picture, 1)?, plane::<u16>(picture, 2)?);
            let (u_full, v_full);
            let ((u, us), (v, vs)) = if (sx, sy) == (0, 0) {
                ((u, us), (v, vs))
            } else {
                u_full = upsample(u, us, width as usize, height as usize, sx, sy, siting);
                v_full = upsample(v, vs, width as usize, height as usize, sx, sy, siting);
                ((&u_full[..], width as usize), (&v_full[..], width as usize))
            };
            let image = YuvPlanarImage { y_plane: y, y_stride: ys as u32, u_plane: u, u_stride: us as u32, v_plane: v, v_stride: vs as u32, width, height };
            let m = matrix(coefficients);
            match bits {
                10 => yuv::i410_to_rgba(&image, &mut rgba, stride, range, m),
                12 => yuv::i412_to_rgba(&image, &mut rgba, stride, range, m),
                _ => return Err(Error::Unsupported("this bit depth")),
            }
            .map_err(failed)?;
        }
    }
    Ok(Picture { width, height, rgba })
}

/// The alpha item's luma as the picture's alpha, in its own range; colours un-premultiplied when
/// the file says they were premultiplied.
fn add_alpha(picture: &mut Picture, alpha: &Dav1dPicture, premultiplied: bool) -> Result<(), Error> {
    if alpha.p.w as u32 != picture.width || alpha.p.h as u32 != picture.height {
        return Err(Error::Unsupported("an alpha item of another size"));
    }
    // SAFETY: as in `to_rgba`.
    let sequence = unsafe { alpha.seq_hdr.ok_or(Error::Decode(-22))?.as_ref() };
    let max = ((1u32 << alpha.p.bpc) - 1) as f32;
    let (low, span) = if sequence.color_range != 0 { (0., max) } else { (16. * (max + 1.) / 256., 219. * (max + 1.) / 256.) };
    let width = picture.width as usize;
    // SAFETY: the plane is read with the sample type of its bit depth.
    let sample: Box<dyn Fn(usize, usize) -> f32> = unsafe {
        if alpha.p.bpc == 8 {
            let (p, s) = plane::<u8>(alpha, 0)?;
            Box::new(move |x, y| p[y * s + x] as f32)
        } else {
            let (p, s) = plane::<u16>(alpha, 0)?;
            Box::new(move |x, y| p[y * s + x] as f32)
        }
    };
    for y in 0..picture.height as usize {
        for x in 0..width {
            let a = ((sample(x, y) - low) / span * 255.).round().clamp(0., 255.) as u8;
            let pixel = &mut picture.rgba[(y * width + x) * 4..][..4];
            pixel[3] = a;
            if premultiplied && a != 0 && a != 255 {
                for c in &mut pixel[..3] {
                    *c = ((*c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                }
            }
        }
    }
    Ok(())
}

/// A grid's tiles, row by row, put together and cut to the grid's size (0: the tiles' own).
fn assemble(tiles: &[Picture], rows: usize, columns: usize, width: u32, height: u32) -> Result<Picture, Error> {
    let (tile_width, tile_height) = (tiles[0].width, tiles[0].height);
    if tiles.iter().any(|t| t.width != tile_width || t.height != tile_height) {
        return Err(Error::Unsupported("grid tiles of different sizes"));
    }
    let full_width = tile_width.checked_mul(columns as u32).ok_or(Error::Unsupported("so large a grid"))?;
    let full_height = tile_height.checked_mul(rows as u32).ok_or(Error::Unsupported("so large a grid"))?;
    let width = if width == 0 { full_width } else { width.min(full_width) };
    let height = if height == 0 { full_height } else { height.min(full_height) };
    if width as u64 * height as u64 > MAX_PIXELS as u64 {
        return Err(Error::Unsupported("so large a picture"));
    }
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for (index, tile) in tiles.iter().enumerate() {
        let (x0, y0) = ((index % columns) as u32 * tile_width, (index / columns) as u32 * tile_height);
        if x0 >= width || y0 >= height {
            continue;
        }
        let w = (tile_width.min(width - x0) * 4) as usize;
        for row in 0..tile_height.min(height - y0) {
            let from = (row * tile_width * 4) as usize;
            let to = (((y0 + row) * width + x0) * 4) as usize;
            rgba[to..to + w].copy_from_slice(&tile.rgba[from..from + w]);
        }
    }
    Ok(Picture { width, height, rgba })
}

/// The `clap` box's rectangle (x, y, width, height) in a `width × height` picture, when it is a
/// whole-pixel one inside it (libavif's `avifCropRectFromCleanApertureBox`); `None` leaves the
/// picture uncropped.
fn crop_rect(clap: &CleanAperture, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    // A whole number of pixels, and the offset of its centre from the picture's centre.
    let whole = |n: u32, d: u32| (d != 0 && n % d == 0).then(|| n / d);
    let (w, h) = (whole(clap.width_n, clap.width_d)?, whole(clap.height_n, clap.height_d)?);
    // left = offset + (size - clap size) / 2, which must come out whole.
    let start = |off_n: i32, off_d: u32, size: u32, clap_size: u32| -> Option<u32> {
        if off_d == 0 || clap_size == 0 || clap_size > size {
            return None;
        }
        let numerator = 2 * off_n as i64 + (size as i64 - clap_size as i64) * off_d as i64;
        let denominator = 2 * off_d as i64;
        (numerator % denominator == 0 && numerator >= 0).then(|| (numerator / denominator) as u32)
    };
    let (x, y) = (start(clap.horiz_off_n, clap.horiz_off_d, width, w)?, start(clap.vert_off_n, clap.vert_off_d, height, h)?);
    (x.checked_add(w)? <= width && y.checked_add(h)? <= height).then_some((x, y, w, h))
}

fn crop(picture: &Picture, x: u32, y: u32, width: u32, height: u32) -> Picture {
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for row in y..y + height {
        let start = ((row * picture.width + x) * 4) as usize;
        rgba.extend_from_slice(&picture.rgba[start..start + width as usize * 4]);
    }
    Picture { width, height, rgba }
}

/// `irot`: turned `angle` degrees anticlockwise (0, 90, 180 or 270).
fn rotate(picture: &Picture, angle: u16) -> Picture {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (width, height) = if angle % 180 == 90 { (h, w) } else { (w, h) };
    let mut rgba = vec![0u8; picture.rgba.len()];
    for y in 0..height {
        for x in 0..width {
            // The source pixel of (x, y).
            let (sx, sy) = match angle % 360 {
                90 => (w - 1 - y, x),
                180 => (w - 1 - x, h - 1 - y),
                270 => (y, h - 1 - x),
                _ => (x, y),
            };
            rgba[(y * width + x) * 4..][..4].copy_from_slice(&picture.rgba[(sy * w + sx) * 4..][..4]);
        }
    }
    Picture { width: width as u32, height: height as u32, rgba }
}

/// `imir`: axis 0 exchanges top and bottom, axis 1 left and right (ISO/IEC 23008-12:2022).
fn flip(picture: &Picture, axis: u8) -> Picture {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let mut rgba = vec![0u8; picture.rgba.len()];
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = if axis == 0 { (x, h - 1 - y) } else { (w - 1 - x, y) };
            rgba[(y * w + x) * 4..][..4].copy_from_slice(&picture.rgba[(sy * w + sx) * 4..][..4]);
        }
    }
    Picture { width: picture.width, height: picture.height, rgba }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
