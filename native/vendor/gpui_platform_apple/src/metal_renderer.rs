use crate::metal_atlas::MetalAtlas;
use anyhow::{Context as _, Result};
use block2::RcBlock;
// WAFTMAIL: `Backdrop`, `Corners`, `DrawOrder` and `point` are for backdrop filters.
use gpui::{
    AtlasTextureId, Backdrop, Bounds, ContentMask, Corners, DevicePixels, DrawOrder, PaintSurface,
    PaintedPath, PrimitiveBatch, ScaledPixels, Scene, Size, point, quad_depth, quad_depth_scale,
    size,
};
#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
use image::RgbaImage;
use objc2::{Message, rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::{CFRetained, CGSize};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceDisplayP3};
use objc2_core_video::{
    CVMetalTexture, CVMetalTextureCache, CVMetalTextureGetTexture, CVPixelBufferGetHeight,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
    CVPixelBufferGetWidthOfPlane, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, kCVReturnSuccess,
};
use objc2_foundation::{NSRange, NSString};
#[cfg(any(test, feature = "bench-support"))]
use objc2_metal::MTLCommandBufferStatus;
#[cfg(target_os = "macos")]
use objc2_metal::MTLCopyAllDevices;
// WAFTMAIL: `MTLOrigin` and `MTLSize` (below) are used by backdrop filters too.
#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
use objc2_metal::MTLRegion;
use objc2_metal::{
    MTLBlendFactor, MTLBlendOperation, MTLBuffer, MTLClearColor, MTLCommandBuffer,
    MTLCommandEncoder, MTLCommandQueue, MTLCompareFunction, MTLCreateSystemDefaultDevice,
    MTLDepthStencilDescriptor, MTLDepthStencilState, MTLDevice, MTLDrawable, MTLGPUFamily,
    MTLLibrary, MTLLoadAction, MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder,
    MTLRenderPassDescriptor, MTLRenderPipelineDescriptor, MTLRenderPipelineState,
    MTLResourceOptions, MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage, MTLViewport,
};
// WAFTMAIL: backdrop filters copy regions of the target.
use objc2_metal::{MTLBlitCommandEncoder, MTLOrigin, MTLSize};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use parking_lot::Mutex;

#[cfg(feature = "bench-support")]
use std::collections::VecDeque;
use std::{cell::Cell, mem, mem::MaybeUninit, ops::Range, ptr, slice, sync::Arc};

#[cfg(not(feature = "runtime_shaders"))]
const SHADERS_METALLIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shaders.metallib"));
#[cfg(feature = "runtime_shaders")]
const SHADERS_SOURCE_FILE: &str = include_str!(concat!(env!("OUT_DIR"), "/stitched_shaders.metal"));
/// Metal requires the offset a buffer is bound at to be 256-byte aligned.
const INSTANCE_BUFFER_ALIGNMENT: usize = 256;
const MAX_INSTANCE_BUFFER_SIZE: usize = 256 * 1024 * 1024;

pub type Context = Arc<Mutex<InstanceBufferPool>>;
pub type Renderer = MetalRenderer;

pub fn new_renderer(
    context: self::Context,
    transparent: bool,
    use_display_p3: bool,
) -> Result<Renderer> {
    MetalRenderer::new(context, transparent, use_display_p3)
}

pub struct InstanceBufferPool {
    buffer_size: usize,
    buffers: Vec<InstanceBuffer>,
}

impl Default for InstanceBufferPool {
    fn default() -> Self {
        Self {
            buffer_size: 2 * 1024 * 1024,
            buffers: Vec::new(),
        }
    }
}

struct InstanceBuffer {
    metal_buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    size: usize,
}

// SAFETY: Each buffer has one CPU writer and returns to the mutex-protected pool only after GPU completion.
unsafe impl Send for InstanceBuffer {}

impl InstanceBufferPool {
    pub(crate) fn reset(&mut self, buffer_size: usize) {
        self.buffer_size = buffer_size;
        self.buffers.clear();
    }

    fn acquire(
        &mut self,
        device: &ProtocolObject<dyn MTLDevice>,
        unified_memory: bool,
    ) -> Result<InstanceBuffer> {
        if let Some(buffer) = self.buffers.pop() {
            return Ok(buffer);
        }
        let options = if unified_memory {
            MTLResourceOptions::StorageModeShared
                // Buffers are write only which can benefit from the combined cache
                // https://developer.apple.com/documentation/metal/mtlresourceoptions/cpucachemodewritecombined
                | MTLResourceOptions::CPUCacheModeWriteCombined
        } else {
            MTLResourceOptions::StorageModeManaged
        };
        let buffer = device
            .newBufferWithLength_options(self.buffer_size, options)
            .with_context(|| format!("allocating {}-byte instance buffer", self.buffer_size))?;
        Ok(InstanceBuffer {
            metal_buffer: buffer,
            size: self.buffer_size,
        })
    }

    fn release(&mut self, buffer: InstanceBuffer) {
        if buffer.size == self.buffer_size {
            self.buffers.push(buffer)
        }
    }
}

pub struct MetalRenderer {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    layer: Option<Retained<CAMetalLayer>>,
    is_apple_gpu: bool,
    is_unified_memory: bool,
    presents_with_transaction: bool,
    /// For headless rendering, tracks whether output should be opaque
    opaque: bool,
    /// Whether the last scene drawn to the layer let native views show through it.
    shows_native_views: bool,
    command_queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    path_tiles_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    shadows_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    quads_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    opaque_quads_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    underlines_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    monochrome_sprites_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    polychrome_sprites_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    surfaces_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    native_views_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// WAFTMAIL: the horizontal blur of a backdrop filter, into a half-float texture.
    backdrop_blur_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// WAFTMAIL: the vertical blur of a downsampled backdrop filter.
    backdrop_blur_vertical_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// WAFTMAIL: the downsampling of a backdrop filter with a wide blur.
    backdrop_downsample_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// WAFTMAIL: the vertical blur, saturation and clip of a backdrop filter, drawing it back.
    backdrop_composite_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// WAFTMAIL: textures backdrop filters copy and blur into, kept for the next frame.
    backdrop_textures: Vec<BackdropTexture>,
    /// WAFTMAIL: whether the layer's drawables can be read, which backdrop filters need.
    readable_drawables: bool,
    depth_write_state: Retained<ProtocolObject<dyn MTLDepthStencilState>>,
    depth_test_state: Retained<ProtocolObject<dyn MTLDepthStencilState>>,
    depth_texture: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
    sprite_atlas: Arc<MetalAtlas>,
    core_video_texture_cache: CFRetained<CVMetalTextureCache>,
    /// Offscreen render target reused across `render_scene` calls when
    /// rendering headlessly without reading pixels back.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    headless_render_target: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
}

impl MetalRenderer {
    /// Creates a new MetalRenderer with a CAMetalLayer for window-based rendering.
    pub fn new(
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
        transparent: bool,
        use_display_p3: bool,
    ) -> Result<Self> {
        let device = Self::create_device()?;
        let layer = CAMetalLayer::new();
        Self::configure_layer(&layer, &device, transparent, use_display_p3);
        Self::new_internal(device, Some(layer), !transparent, instance_buffer_pool)
    }

    /// Creates a renderer for a CAMetalLayer owned by a platform view, such as
    /// the backing layer UIKit creates for a view whose `layerClass` is
    /// `CAMetalLayer`. The renderer retains the layer.
    pub fn from_layer(
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
        layer: &CAMetalLayer,
        transparent: bool,
    ) -> Result<Self> {
        let device = Self::create_device()?;
        let layer = layer.retain();
        Self::configure_layer(&layer, &device, transparent, false);
        Self::new_internal(device, Some(layer), !transparent, instance_buffer_pool)
    }

    fn configure_layer(
        layer: &CAMetalLayer,
        device: &ProtocolObject<dyn MTLDevice>,
        transparent: bool,
        use_display_p3: bool,
    ) {
        layer.setDevice(Some(device));
        layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        if use_display_p3 {
            // SAFETY: The constant is extern, from Core Graphics
            let display_p3_name = unsafe { kCGColorSpaceDisplayP3 };
            if let Some(display_p3_color_space) = CGColorSpace::with_name(Some(display_p3_name)) {
                layer.setColorspace(Some(&display_p3_color_space));
            } else {
                log::error!("unable to create the Display P3 color space");
            }
        }
        // Support direct-to-display rendering if the window is not transparent
        // https://developer.apple.com/documentation/metal/managing-your-game-window-for-metal-in-macos
        layer.setOpaque(!transparent);
        layer.setMaximumDrawableCount(3);
        // Allow texture reading for visual tests and UI automation screenshots
        // (captures without ScreenCaptureKit). Only debug builds pay the
        // presentation cost, even when `test-support` is compiled in.
        // WAFTMAIL: frames with backdrop filters turn it off too (see `draw`).
        layer.setFramebufferOnly(framebuffer_only_by_default());
        layer.setNeedsDisplayOnBoundsChange(true);
        // UIKit sizes a view's backing layer itself; only AppKit-hosted
        // layers need to track their superlayer's bounds.
        #[cfg(target_os = "macos")]
        layer.setAutoresizingMask(
            objc2_quartz_core::CAAutoresizingMask::LayerWidthSizable
                | objc2_quartz_core::CAAutoresizingMask::LayerHeightSizable,
        );
    }

    /// Creates a new headless MetalRenderer for offscreen rendering without a window.
    ///
    /// This renderer can render scenes to images without requiring a CAMetalLayer,
    /// window, or AppKit. Use `render_scene_to_image()` to render scenes.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn new_headless(instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>) -> Result<Self> {
        let device = Self::create_device()?;
        Self::new_internal(device, None, true, instance_buffer_pool)
    }

    #[cfg(target_os = "macos")]
    fn create_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        // Prefer low‐power integrated GPUs on Intel Mac. On Apple
        // Silicon, there is only ever one GPU, so this is equivalent to
        // `metal::Device::system_default()`.
        if let Some(device) = MTLCopyAllDevices()
            .iter()
            .min_by_key(|device| (device.isRemovable(), !device.isLowPower()))
        {
            Ok(device)
        } else {
            // For some reason `all()` can return an empty list, see https://github.com/zed-industries/zed/issues/37689
            // In that case, we fall back to the system default device.
            log::error!(
                "Unable to enumerate Metal devices; attempting to use system default device"
            );
            Self::system_default_device()
        }
    }

    #[cfg(target_os = "ios")]
    fn create_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        Self::system_default_device()
    }

    fn system_default_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        MTLCreateSystemDefaultDevice().context("accessing a compatible Metal device")
    }

    fn new_internal(
        device: Retained<ProtocolObject<dyn MTLDevice>>,
        layer: Option<Retained<CAMetalLayer>>,
        opaque: bool,
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
    ) -> Result<Self> {
        #[cfg(feature = "runtime_shaders")]
        let library = device
            .newLibraryWithSource_options_error(
                &NSString::from_str(SHADERS_SOURCE_FILE),
                Some(&objc2_metal::MTLCompileOptions::new()),
            )
            .context("building Metal library")?;
        #[cfg(not(feature = "runtime_shaders"))]
        let library = device
            .newLibraryWithData_error(&dispatch2::DispatchData::from_static_bytes(
                SHADERS_METALLIB,
            ))
            .context("loading Metal library")?;

        // Shared memory can be used only if CPU and GPU share the same memory space.
        // https://developer.apple.com/documentation/metal/setting-resource-storage-modes
        // iOS does not support managed resources. Its simulator may report a
        // non-unified host GPU even though resources must still use shared storage.
        let is_unified_memory = cfg!(target_os = "ios") || device.hasUnifiedMemory();
        // Only Apple GPUs can create shared-storage textures on macOS.
        // https://developer.apple.com/documentation/metal/mtlgpufamily
        let is_apple_gpu = device.supportsFamily(MTLGPUFamily::Apple1);

        let path_tiles_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "path_tiles",
            "path_tile_vertex",
            "path_tile_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let shadows_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "shadows",
            "shadow_vertex",
            "shadow_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let quads_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "quads",
            "quad_vertex",
            "quad_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let opaque_quads_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "opaque_quads",
            "opaque_quad_vertex",
            "opaque_quad_fragment",
            MTLPixelFormat::BGRA8Unorm,
            false,
        )?;
        let underlines_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "underlines",
            "underline_vertex",
            "underline_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let monochrome_sprites_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "monochrome_sprites",
            "monochrome_sprite_vertex",
            "monochrome_sprite_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let polychrome_sprites_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "polychrome_sprites",
            "polychrome_sprite_vertex",
            "polychrome_sprite_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let surfaces_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "surfaces",
            "surface_vertex",
            "surface_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        // Blending is off so that the transparent output replaces what was drawn beneath it.
        let native_views_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "native_views",
            "native_view_vertex",
            "native_view_fragment",
            MTLPixelFormat::BGRA8Unorm,
            false,
        )?;

        // WAFTMAIL: backdrop filters.
        let backdrop_blur_pipeline_state =
            build_backdrop_pass_pipeline_state(&device, &library, "backdrop_blur_fragment")?;
        let backdrop_blur_vertical_pipeline_state = build_backdrop_pass_pipeline_state(
            &device,
            &library,
            "backdrop_blur_vertical_fragment",
        )?;
        let backdrop_downsample_pipeline_state =
            build_backdrop_pass_pipeline_state(&device, &library, "backdrop_downsample_fragment")?;
        let backdrop_composite_pipeline_state =
            build_backdrop_composite_pipeline_state(&device, &library)?;

        let depth_write_state = build_depth_stencil_state(&device, true)?;
        let depth_test_state = build_depth_stencil_state(&device, false)?;

        let command_queue = device.newCommandQueue().context("creating command queue")?;
        let supports_shared_storage = cfg!(target_os = "ios") || is_apple_gpu;
        #[expect(
            clippy::arc_with_non_send_sync,
            reason = "PlatformWindow::sprite_atlas requires Arc, not Send or Sync"
        )]
        let sprite_atlas = Arc::new(MetalAtlas::new(device.clone(), supports_shared_storage));
        let mut cache = ptr::null_mut();
        // SAFETY: The output pointer is writable and both optional attribute dictionaries are absent.
        let status = unsafe {
            CVMetalTextureCache::create(None, None, &device, None, ptr::NonNull::from(&mut cache))
        };
        anyhow::ensure!(
            status == kCVReturnSuccess,
            "creating CoreVideo Metal texture cache: status {status}"
        );
        let cache = ptr::NonNull::new(cache).context("retrieving CoreVideo Metal texture cache")?;
        // SAFETY: The successful create call transfers ownership of this non-null cache.
        let core_video_texture_cache = unsafe { CFRetained::from_raw(cache) };

        Ok(Self {
            device,
            layer,
            presents_with_transaction: false,
            is_apple_gpu,
            is_unified_memory,
            opaque,
            shows_native_views: false,
            command_queue,
            path_tiles_pipeline_state,
            shadows_pipeline_state,
            quads_pipeline_state,
            opaque_quads_pipeline_state,
            underlines_pipeline_state,
            monochrome_sprites_pipeline_state,
            polychrome_sprites_pipeline_state,
            surfaces_pipeline_state,
            native_views_pipeline_state,
            // WAFTMAIL: backdrop filters.
            backdrop_blur_pipeline_state,
            backdrop_blur_vertical_pipeline_state,
            backdrop_downsample_pipeline_state,
            backdrop_composite_pipeline_state,
            backdrop_textures: Vec::new(),
            readable_drawables: !framebuffer_only_by_default(),
            depth_write_state,
            depth_test_state,
            depth_texture: None,
            instance_buffer_pool,
            sprite_atlas,
            core_video_texture_cache,
            #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
            headless_render_target: None,
        })
    }

    pub fn layer(&self) -> Option<&CAMetalLayer> {
        self.layer.as_deref()
    }

    pub fn layer_ptr(&self) -> *mut CAMetalLayer {
        self.layer
            .as_ref()
            .map(|layer| Retained::as_ptr(layer).cast_mut())
            .unwrap_or(ptr::null_mut())
    }

    pub fn sprite_atlas(&self) -> &Arc<MetalAtlas> {
        &self.sprite_atlas
    }

    pub fn presents_with_transaction(&self) -> bool {
        self.presents_with_transaction
    }

    pub fn set_presents_with_transaction(&mut self, presents_with_transaction: bool) {
        self.presents_with_transaction = presents_with_transaction;
        if let Some(layer) = &self.layer {
            layer.setPresentsWithTransaction(presents_with_transaction);
        }
    }

    pub fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        if let Some(layer) = &self.layer {
            layer.setDrawableSize(CGSize::new(size.width.0 as f64, size.height.0 as f64));
        }
    }

    pub fn update_transparency(&mut self, transparent: bool) {
        self.opaque = !transparent;
        if let Some(layer) = &self.layer {
            layer.setOpaque(self.opaque && !self.shows_native_views);
        }
    }

    pub fn destroy(&self) {
        // nothing to do
    }

    pub fn draw(&mut self, scene: &Scene) {
        let layer = match &self.layer {
            Some(l) => l.clone(),
            None => {
                log::error!(
                    "draw() called on headless renderer - use render_scene_to_image() instead"
                );
                return;
            }
        };
        // Native views sit beneath the layer, so it can only be opaque, and
        // eligible for direct-to-display presentation, while none are showing.
        let shows_native_views = !scene.native_views.is_empty();
        if shows_native_views != self.shows_native_views {
            self.shows_native_views = shows_native_views;
            layer.setOpaque(self.opaque && !shows_native_views);
        }
        // WAFTMAIL: backdrop filters copy from the drawable, which a framebuffer-only one
        // doesn't allow. Only frames that have them give that up.
        let readable_drawables = !scene.backdrops.is_empty() || !framebuffer_only_by_default();
        if readable_drawables != self.readable_drawables {
            self.readable_drawables = readable_drawables;
            layer.setFramebufferOnly(!readable_drawables);
        }
        let Some(drawable) = layer.nextDrawable() else {
            log::error!(
                "failed to retrieve next drawable, drawable size: {:?}",
                layer.drawableSize()
            );
            return;
        };
        // The drawable was sized when the layer handed it out, which can be
        // before a resize the layer has since taken.
        let texture = drawable.texture();
        let viewport_size: Size<DevicePixels> = size(
            (texture.width() as i32).into(),
            (texture.height() as i32).into(),
        );

        let command_buffer = match self.render_frame(scene, &drawable.texture(), viewport_size) {
            Ok(command_buffer) => command_buffer,
            Err(error) => {
                log::error!("failed to render: {error:#}");
                return;
            }
        };

        if self.presents_with_transaction {
            command_buffer.commit();
            command_buffer.waitUntilScheduled();
            drawable.present();
        } else {
            command_buffer.presentDrawable(ProtocolObject::from_ref(&*drawable));
            command_buffer.commit();
        }
    }

    fn render_frame(
        &mut self,
        scene: &Scene,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let mut writer = InstanceBufferWriter::new(
            &self.device,
            &self.instance_buffer_pool,
            self.is_unified_memory,
        )?;
        let instance_bindings = write_instances(scene, &mut writer).with_context(|| {
            format!(
                "writing instance data: {} paths, {} shadows, {} quads, {} underlines, {} mono, {} poly, {} surfaces",
                scene.paths.len(),
                scene.shadows.len(),
                scene.quads.len(),
                scene.underlines.len(),
                scene.monochrome_sprites.len(),
                scene.polychrome_sprites.len(),
                scene.surfaces.len(),
            )
        })?;
        let mut surface_textures = Vec::new();
        // WAFTMAIL: frames without backdrop filters (or whose target can't be read) are drawn
        // exactly as before, in one pass.
        let mut backdrops = backdrop_work(scene, texture, viewport_size);
        let command_buffer = if backdrops.is_empty() {
            // The filtered path retires unused textures at the end of a frame. Do the
            // same on the first plain frame after a sheet closes. In-flight command
            // buffers retain their own references until the GPU has finished with them.
            self.backdrop_textures.clear();
            self.draw_primitives_to_texture(
                scene,
                &instance_bindings,
                texture,
                viewport_size,
                &mut surface_textures,
            )?
        } else {
            write_backdrop_taps(&mut backdrops, &mut writer)?;
            self.draw_primitives_with_backdrops(
                scene,
                &instance_bindings,
                texture,
                viewport_size,
                &mut surface_textures,
                &mut backdrops,
            )?
        };

        let instance_buffer_pool = self.instance_buffer_pool.clone();
        let atlas_frame = self.sprite_atlas.begin_frame();
        let frame_resources = Cell::new(Some((writer.finish(), surface_textures, atlas_frame)));
        let block = RcBlock::new(
            move |_: ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                if let Some((instance_buffer, _surface_textures, atlas_frame)) =
                    frame_resources.take()
                {
                    drop(atlas_frame);
                    instance_buffer_pool.lock().release(instance_buffer);
                }
            },
        );
        // SAFETY: Metal copies the live block and invokes it once after this frame completes.
        // Its captures own the frame resources and use the pool mutex when returning the buffer.
        unsafe {
            command_buffer.addCompletedHandler(RcBlock::as_ptr(&block));
        }

        Ok(command_buffer)
    }

    /// Renders the scene to a texture and returns the pixel data as an RGBA image.
    /// This does not present the frame to screen - useful for visual testing
    /// where we want to capture what would be rendered without displaying it.
    ///
    /// Note: This requires a layer-backed renderer. For headless rendering,
    /// use `render_scene_to_image()` instead.
    #[cfg(any(test, feature = "test-support"))]
    pub fn render_to_image(&mut self, scene: &Scene) -> Result<RgbaImage> {
        let layer = self
            .layer
            .clone()
            .ok_or_else(|| anyhow::anyhow!("render_to_image requires a layer-backed renderer"))?;
        let viewport_size = layer.drawableSize();
        let viewport_size: Size<DevicePixels> = size(
            (viewport_size.width.ceil() as i32).into(),
            (viewport_size.height.ceil() as i32).into(),
        );
        // Taking a drawable would cost the window one of its few drawables,
        // so render into a texture we own.
        self.render_offscreen(scene, viewport_size)
    }

    /// Renders a scene to an image without requiring a window or CAMetalLayer.
    ///
    /// This is the primary method for headless rendering. It creates an offscreen
    /// texture, renders the scene to it, and returns the pixel data as an RGBA image.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<RgbaImage> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_scene_to_image: {:?}", size);
        }

        // Headless callers do not have a Cocoa event-loop pool to release
        // autoreleased command buffers and render-pass descriptors.
        objc2::rc::autoreleasepool(|_| self.render_offscreen(scene, size))
    }

    /// Renders a scene into a new offscreen texture of `size` and reads it
    /// back, without presenting anything.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    fn render_offscreen(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<RgbaImage> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_offscreen: {:?}", size);
        }

        let texture_descriptor = MTLTextureDescriptor::new();
        // SAFETY: The dimensions are positive and this descriptor creates a 2D texture.
        unsafe {
            texture_descriptor.setWidth(size.width.0 as usize);
            texture_descriptor.setHeight(size.height.0 as usize);
        }
        texture_descriptor.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        texture_descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        // Like the atlas, only Apple GPUs can create shared textures on macOS;
        // Intel Macs cannot, even with unified memory. iOS has no managed storage.
        let uses_shared_storage = cfg!(target_os = "ios") || self.is_apple_gpu;
        texture_descriptor.setStorageMode(if uses_shared_storage {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        });
        let target_texture = self
            .device
            .newTextureWithDescriptor(&texture_descriptor)
            .context("allocating offscreen render target")?;

        let command_buffer = self.render_frame(scene, &target_texture, size)?;

        // Managed textures require an explicit blit synchronize before the CPU
        // can read back the rendered data. Without this, get_bytes returns
        // stale zeros.
        if !uses_shared_storage {
            let blit = command_buffer
                .blitCommandEncoder()
                .context("creating blit command encoder")?;
            blit.synchronizeResource(ProtocolObject::from_ref(&*target_texture));
            blit.endEncoding();
        }

        command_buffer.commit();
        command_buffer.waitUntilCompleted();

        read_texture_to_image(&target_texture)
    }

    /// Renders a scene to a reused offscreen texture without reading pixels
    /// back or blocking on GPU completion.
    ///
    /// This mirrors the CPU cost of presenting a frame to a window (scene
    /// encoding, instance buffer writes, command submission) and is used by
    /// headless benchmark rendering, where the produced pixels are never
    /// inspected.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn render_scene(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_scene: {:?}", size);
        }

        objc2::rc::autoreleasepool(|_| {
            let needs_new_target = self.headless_render_target.as_ref().is_none_or(|texture| {
                texture.width() != size.width.0 as usize
                    || texture.height() != size.height.0 as usize
            });
            if needs_new_target {
                let texture_descriptor = MTLTextureDescriptor::new();
                unsafe {
                    texture_descriptor.setWidth(size.width.0 as usize);
                    texture_descriptor.setHeight(size.height.0 as usize);
                }
                texture_descriptor.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
                texture_descriptor
                    .setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
                texture_descriptor.setStorageMode(MTLStorageMode::Private);
                self.headless_render_target = Some(
                    self.device
                        .newTextureWithDescriptor(&texture_descriptor)
                        .context("allocating headless render target")?,
                );
            }
            let target_texture = self
                .headless_render_target
                .clone()
                .context("retrieving headless render target")?;

            let command_buffer = self.render_frame(scene, &target_texture, size)?;

            // Commit without waiting, mirroring presentation to a real window where
            // the CPU doesn't block on the GPU.
            command_buffer.commit();
            Ok(command_buffer)
        })
    }

    fn draw_primitives_to_texture(
        &mut self,
        scene: &Scene,
        instance_bindings: &InstanceBindings,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let command_queue = self.command_queue.clone();
        let command_buffer = command_queue
            .commandBuffer()
            .context("creating command buffer")?;
        let alpha = if self.opaque { 1. } else { 0. };
        let depth_texture = self.depth_texture_matching(texture)?;

        let command_encoder = new_command_encoder_for_texture(
            &command_buffer,
            texture,
            &depth_texture,
            viewport_size,
            MTLClearColor {
                red: 0.,
                green: 0.,
                blue: 0.,
                alpha,
            },
        )?;
        let depth_scale = quad_depth_scale(scene.quads.len());
        // SAFETY: Metal copies both values, which match every vertex shader's
        // `GlobalInputIndex_ViewportSize` and `GlobalInputIndex_DepthScale` arguments.
        unsafe {
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&viewport_size).cast(),
                mem::size_of_val(&viewport_size),
                GlobalInputIndex::ViewportSize as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&depth_scale).cast(),
                mem::size_of_val(&depth_scale),
                GlobalInputIndex::DepthScale as usize,
            );
        }

        self.draw_opaque_quads(scene.quads.len(), instance_bindings, &command_encoder);
        command_encoder.setDepthStencilState(Some(&self.depth_test_state));

        // WAFTMAIL: each batch is drawn by `draw_batch`, which holds the loop's body unchanged.
        let mut cursors = BatchCursors::default();
        for batch in scene.batches() {
            if let Err(error) = self.draw_batch(
                scene,
                batch,
                &mut cursors,
                depth_scale,
                viewport_size,
                instance_bindings,
                &command_encoder,
                surface_textures,
            ) {
                command_encoder.endEncoding();
                return Err(error);
            }
        }

        command_encoder.endEncoding();

        Ok(command_buffer)
    }

    /// Draws one batch of the scene. WAFTMAIL: taken out of `draw_primitives_to_texture`
    /// unchanged, for `draw_primitives_with_backdrops` to share.
    #[allow(clippy::too_many_arguments)]
    fn draw_batch(
        &mut self,
        scene: &Scene,
        batch: PrimitiveBatch,
        cursors: &mut BatchCursors,
        depth_scale: f32,
        viewport_size: Size<DevicePixels>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<()> {
        // Quad shaders assign each quad its own depth.
        // In every other batch type, the depth is fixed to the position of the quad cursor.
        let (znear, zfar) = if matches!(&batch, PrimitiveBatch::Quads(_)) {
            (0.0, 1.0)
        } else {
            let depth = quad_depth(cursors.quads, depth_scale) as f64;
            (depth, depth)
        };
        command_encoder.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: i32::from(viewport_size.width) as f64,
            height: i32::from(viewport_size.height) as f64,
            znear,
            zfar,
        });

        match batch {
            PrimitiveBatch::Shadows(range) => {
                self.draw_shadows(range, instance_bindings, command_encoder)
            }
            PrimitiveBatch::Quads(range) => {
                cursors.quads += range.len() as u32;
                self.draw_quads(range, instance_bindings, command_encoder)
            }
            PrimitiveBatch::Paths(range) => {
                let tiles_start = cursors.path_tiles;
                cursors.path_tiles += scene.paths[range]
                    .iter()
                    .map(PaintedPath::tile_count)
                    .sum::<usize>();
                self.draw_path_tiles(
                    tiles_start..cursors.path_tiles,
                    instance_bindings,
                    command_encoder,
                )
            }
            PrimitiveBatch::Underlines(range) => {
                self.draw_underlines(range, instance_bindings, command_encoder)
            }
            PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                self.draw_monochrome_sprites(texture_id, range, instance_bindings, command_encoder)
            }
            PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                self.draw_polychrome_sprites(texture_id, range, instance_bindings, command_encoder)
            }
            PrimitiveBatch::Surfaces(range) => {
                self.draw_surfaces(
                    &scene.surfaces[range.clone()],
                    range.start,
                    instance_bindings,
                    command_encoder,
                    surface_textures,
                )?;
            }
            PrimitiveBatch::NativeViews(range) => {
                self.draw_native_views(range, instance_bindings, command_encoder)
            }
            PrimitiveBatch::SubpixelSprites { .. } => unreachable!(),
        }
        Ok(())
    }

    /// WAFTMAIL: draws a frame with backdrop filters. It is drawn in passes split where
    /// backdrops are sampled: each pass draws what is ordered before the next sample, with an
    /// opaque pre-pass of its own quads and a fresh depth buffer (which on Apple GPUs only
    /// exists within a pass), loading what the passes before drew. Between passes the
    /// backdrops sampled there are copied and blurred horizontally (`sample_backdrops`); each
    /// is drawn back where it is ordered (`draw_backdrop`), blurring vertically.
    #[allow(clippy::too_many_arguments)]
    fn draw_primitives_with_backdrops(
        &mut self,
        scene: &Scene,
        instance_bindings: &InstanceBindings,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
        backdrops: &mut [BackdropWork],
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let command_buffer = self
            .command_queue
            .commandBuffer()
            .context("creating command buffer")?;
        let alpha = if self.opaque { 1. } else { 0. };
        let depth_texture = self.depth_texture_matching(texture)?;
        let depth_scale = quad_depth_scale(scene.quads.len());
        for texture in &mut self.backdrop_textures {
            texture.used = false;
        }

        // Samples come before drawing back at the same order, and each order's samples are
        // taken together, between two passes.
        let mut events: Vec<(DrawOrder, BackdropEvent, usize)> = Vec::new();
        for (index, work) in backdrops.iter().enumerate() {
            events.push((work.backdrop.order, BackdropEvent::Sample, index));
            events.push((work.backdrop.composite_order, BackdropEvent::Draw, index));
        }
        events.sort_unstable();
        let mut sample_orders: Vec<DrawOrder> = events
            .iter()
            .filter(|(_, event, _)| *event == BackdropEvent::Sample)
            .map(|(order, _, _)| *order)
            .collect();
        sample_orders.dedup();
        let quads_before =
            |order: DrawOrder| scene.quads.partition_point(|quad| quad.order < order);

        let begin_pass = |renderer: &Self, load: bool, quads: Range<usize>| {
            let command_encoder = new_backdrop_pass_encoder(
                &command_buffer,
                texture,
                &depth_texture,
                viewport_size,
                (!load).then_some(MTLClearColor {
                    red: 0.,
                    green: 0.,
                    blue: 0.,
                    alpha,
                }),
            )?;
            // SAFETY: Metal copies both values, which match every vertex shader's
            // `GlobalInputIndex_ViewportSize` and `GlobalInputIndex_DepthScale` arguments.
            unsafe {
                command_encoder.setVertexBytes_length_atIndex(
                    ptr::NonNull::from(&viewport_size).cast(),
                    mem::size_of_val(&viewport_size),
                    GlobalInputIndex::ViewportSize as usize,
                );
                command_encoder.setVertexBytes_length_atIndex(
                    ptr::NonNull::from(&depth_scale).cast(),
                    mem::size_of_val(&depth_scale),
                    GlobalInputIndex::DepthScale as usize,
                );
            }
            renderer.draw_opaque_quad_range(quads, instance_bindings, &command_encoder);
            command_encoder.setDepthStencilState(Some(&renderer.depth_test_state));
            anyhow::Ok(command_encoder)
        };

        let mut next_sample = 0;
        let first_pass_end = sample_orders
            .first()
            .map_or(scene.quads.len(), |order| quads_before(*order));
        let mut command_encoder = begin_pass(self, false, 0..first_pass_end)?;
        let mut cursors = BatchCursors::default();
        let mut batches = scene.batches();
        let mut pending: Option<PrimitiveBatch> = None;
        let mut next_event = 0;
        loop {
            let batch = pending.take().or_else(|| batches.next());
            let batch_order = batch.as_ref().map(|batch| scene.batch_order(batch));
            while let Some(&(order, event, _)) = events.get(next_event)
                && batch_order.is_none_or(|batch_order| order <= batch_order)
            {
                match event {
                    BackdropEvent::Sample => {
                        command_encoder.endEncoding();
                        let sampled = events[next_event..]
                            .iter()
                            .take_while(|(other, event, _)| {
                                *other == order && *event == BackdropEvent::Sample
                            })
                            .map(|(_, _, index)| *index)
                            .collect::<Vec<_>>();
                        next_event += sampled.len();
                        self.sample_backdrops(
                            &command_buffer,
                            scene,
                            instance_bindings,
                            texture,
                            viewport_size,
                            depth_scale,
                            surface_textures,
                            backdrops,
                            &sampled,
                        )?;
                        next_sample += 1;
                        let pass_start = quads_before(order);
                        let pass_end = sample_orders
                            .get(next_sample)
                            .map_or(scene.quads.len(), |order| quads_before(*order));
                        command_encoder = begin_pass(self, true, pass_start..pass_end)?;
                    }
                    BackdropEvent::Draw => {
                        let index = events[next_event].2;
                        next_event += 1;
                        self.draw_backdrop(
                            &backdrops[index],
                            quad_depth(cursors.quads, depth_scale),
                            viewport_size,
                            &command_encoder,
                        );
                    }
                }
            }
            let Some(batch) = batch else { break };
            // Whatever of the batch is ordered after the next sample or drawing back waits.
            let batch = match events.get(next_event) {
                Some(&(order, _, _)) => {
                    let (before, after) = scene.split_batch(batch, order);
                    pending = after;
                    match before {
                        Some(before) => before,
                        None => continue,
                    }
                }
                None => batch,
            };
            if let Err(error) = self.draw_batch(
                scene,
                batch,
                &mut cursors,
                depth_scale,
                viewport_size,
                instance_bindings,
                &command_encoder,
                surface_textures,
            ) {
                command_encoder.endEncoding();
                return Err(error);
            }
        }
        command_encoder.endEncoding();

        // Textures no backdrop used this frame are let go.
        self.backdrop_textures.retain(|texture| texture.used);
        Ok(command_buffer)
    }

    /// WAFTMAIL: copies the region of the target each of `sampled` covers and blurs it
    /// horizontally, after the pass that drew everything ordered before them. A backdrop
    /// within a Backdrop Root copies what the root drew instead (`draw_backdrop_root`).
    #[allow(clippy::too_many_arguments)]
    fn sample_backdrops(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        scene: &Scene,
        instance_bindings: &InstanceBindings,
        target: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        depth_scale: f32,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
        backdrops: &mut [BackdropWork],
        sampled: &[usize],
    ) -> Result<()> {
        let mut sources = Vec::with_capacity(sampled.len());
        for &index in sampled {
            let backdrop = backdrops[index].backdrop;
            sources.push(match backdrop.root_order {
                Some(root_order) => Some(self.draw_backdrop_root(
                    command_buffer,
                    scene,
                    root_order..backdrop.order,
                    instance_bindings,
                    viewport_size,
                    depth_scale,
                    surface_textures,
                )?),
                None => None,
            });
        }
        let mut copies = Vec::with_capacity(sampled.len());
        for &index in sampled {
            let region = backdrops[index].region;
            let copy = self.backdrop_texture(
                region.size,
                MTLPixelFormat::BGRA8Unorm,
                MTLTextureUsage::ShaderRead,
            )?;
            copies.push(copy);
        }
        let blit = command_buffer
            .blitCommandEncoder()
            .context("creating backdrop blit encoder")?;
        for ((&index, copy), source) in sampled.iter().zip(&copies).zip(&sources) {
            let region = backdrops[index].region;
            let source = source.as_deref().unwrap_or(target);
            // SAFETY: The region lies within the target (`backdrop_work` clamps it), which a
            // Backdrop Root's texture matches; the copy has its size and their pixel format,
            // and Metal retains the textures.
            unsafe {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    source,
                    0,
                    0,
                    MTLOrigin { x: region.origin.x, y: region.origin.y, z: 0 },
                    MTLSize { width: region.size.width, height: region.size.height, depth: 1 },
                    copy,
                    0,
                    0,
                    MTLOrigin { x: 0, y: 0, z: 0 },
                );
            }
        }
        blit.endEncoding();

        for (&index, copy) in sampled.iter().zip(&copies) {
            let work = &backdrops[index];
            let Some(taps) = &work.taps else { continue };
            let usage = MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead;
            let factor = work.instance.downsample as usize;
            let blurred = if factor <= 1 {
                // Blurred horizontally here, vertically as it is drawn back.
                let blurred =
                    self.backdrop_texture(work.region.size, MTLPixelFormat::RGBA16Float, usage)?;
                self.draw_backdrop_pass(
                    command_buffer,
                    &self.backdrop_blur_pipeline_state,
                    &work.instance,
                    taps,
                    copy,
                    &blurred,
                )?;
                blurred
            } else {
                // A wide blur is taken at a fraction of the resolution, both ways, and
                // scaled back up as it is drawn back.
                let size = MTLSize {
                    width: work.region.size.width.div_ceil(factor),
                    height: work.region.size.height.div_ceil(factor),
                    depth: 1,
                };
                let small = self.backdrop_texture(size, MTLPixelFormat::RGBA16Float, usage)?;
                let across = self.backdrop_texture(size, MTLPixelFormat::RGBA16Float, usage)?;
                let blurred = self.backdrop_texture(size, MTLPixelFormat::RGBA16Float, usage)?;
                for (pipeline_state, source, target) in [
                    (&self.backdrop_downsample_pipeline_state, &**copy, &small),
                    (&self.backdrop_blur_pipeline_state, &small, &across),
                    (
                        &self.backdrop_blur_vertical_pipeline_state,
                        &across,
                        &blurred,
                    ),
                ] {
                    self.draw_backdrop_pass(
                        command_buffer,
                        pipeline_state,
                        &work.instance,
                        taps,
                        source,
                        target,
                    )?;
                }
                blurred
            };
            backdrops[index].blurred = Some(blurred);
        }
        Ok(())
    }

    /// WAFTMAIL: one step of filtering a backdrop: fills `target` with `pipeline_state`'s
    /// fragment function, reading `source`.
    fn draw_backdrop_pass(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        pipeline_state: &ProtocolObject<dyn MTLRenderPipelineState>,
        instance: &BackdropInstance,
        taps: &InstanceBinding,
        source: &ProtocolObject<dyn MTLTexture>,
        target: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<()> {
        let descriptor = MTLRenderPassDescriptor::new();
        // SAFETY: Index zero is within the render pass's color attachment array.
        let color_attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
        color_attachment.setTexture(Some(target));
        color_attachment.setLoadAction(MTLLoadAction::DontCare);
        color_attachment.setStoreAction(MTLStoreAction::Store);
        let encoder = command_buffer
            .renderCommandEncoderWithDescriptor(&descriptor)
            .context("creating backdrop filter encoder")?;
        encoder.setRenderPipelineState(pipeline_state);
        // SAFETY: The instance and the taps match the shaders' layouts and slots; Metal copies
        // the instance and retains the buffer and texture.
        unsafe {
            encoder.setFragmentBytes_length_atIndex(
                ptr::NonNull::from(instance).cast(),
                mem::size_of_val(instance),
                BackdropInputIndex::Backdrop as usize,
            );
            encoder.setFragmentBuffer_offset_atIndex(
                Some(&taps.buffer),
                taps.offset,
                BackdropInputIndex::Taps as usize,
            );
            encoder.setFragmentTexture_atIndex(Some(source), BackdropInputIndex::Texture as usize);
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
        }
        encoder.endEncoding();
        Ok(())
    }

    /// WAFTMAIL: draws what is ordered in `orders` into a transparent texture the size of the
    /// target: a backdrop's Backdrop Root (from where it starts up to the backdrop), which the
    /// backdrop samples instead of the target.
    #[allow(clippy::too_many_arguments)]
    fn draw_backdrop_root(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        scene: &Scene,
        orders: Range<DrawOrder>,
        instance_bindings: &InstanceBindings,
        viewport_size: Size<DevicePixels>,
        depth_scale: f32,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        let root = self.backdrop_texture(
            MTLSize {
                width: viewport_size.width.0.max(1) as usize,
                height: viewport_size.height.0.max(1) as usize,
                depth: 1,
            },
            MTLPixelFormat::BGRA8Unorm,
            MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead,
        )?;
        let depth_texture = self.depth_texture_matching(&root)?;
        let command_encoder = new_backdrop_pass_encoder(
            command_buffer,
            &root,
            &depth_texture,
            viewport_size,
            Some(MTLClearColor {
                red: 0.,
                green: 0.,
                blue: 0.,
                alpha: 0.,
            }),
        )?;
        // SAFETY: Metal copies both values, which match every vertex shader's
        // `GlobalInputIndex_ViewportSize` and `GlobalInputIndex_DepthScale` arguments.
        unsafe {
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&viewport_size).cast(),
                mem::size_of_val(&viewport_size),
                GlobalInputIndex::ViewportSize as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&depth_scale).cast(),
                mem::size_of_val(&depth_scale),
                GlobalInputIndex::DepthScale as usize,
            );
        }
        let quads_before =
            |order: DrawOrder| scene.quads.partition_point(|quad| quad.order < order);
        self.draw_opaque_quad_range(
            quads_before(orders.start)..quads_before(orders.end),
            instance_bindings,
            &command_encoder,
        );
        command_encoder.setDepthStencilState(Some(&self.depth_test_state));

        let mut cursors = BatchCursors::default();
        for batch in scene.batches() {
            let (before, rest) = scene.split_batch(batch, orders.start);
            if let Some(before) = before {
                cursors.skip(scene, &before);
            }
            let Some((Some(inside), _)) = rest.map(|rest| scene.split_batch(rest, orders.end))
            else {
                continue;
            };
            if let Err(error) = self.draw_batch(
                scene,
                inside,
                &mut cursors,
                depth_scale,
                viewport_size,
                instance_bindings,
                &command_encoder,
                surface_textures,
            ) {
                command_encoder.endEncoding();
                return Err(error);
            }
        }
        command_encoder.endEncoding();
        Ok(root)
    }

    /// WAFTMAIL: draws a sampled backdrop back into the target: blurred vertically,
    /// saturated, clipped to the element, at `depth` so that the opaque quads painted after it
    /// cover it.
    fn draw_backdrop(
        &self,
        work: &BackdropWork,
        depth: f32,
        viewport_size: Size<DevicePixels>,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        let (Some(blurred), Some(taps)) = (&work.blurred, &work.taps) else {
            return;
        };
        command_encoder.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: i32::from(viewport_size.width) as f64,
            height: i32::from(viewport_size.height) as f64,
            znear: depth as f64,
            zfar: depth as f64,
        });
        command_encoder.setRenderPipelineState(&self.backdrop_composite_pipeline_state);
        // SAFETY: The instance and the taps match the shaders' layouts and slots; Metal copies
        // the instance and retains the buffer and texture.
        unsafe {
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&work.instance).cast(),
                mem::size_of_val(&work.instance),
                BackdropInputIndex::Backdrop as usize,
            );
            command_encoder.setFragmentBytes_length_atIndex(
                ptr::NonNull::from(&work.instance).cast(),
                mem::size_of_val(&work.instance),
                BackdropInputIndex::Backdrop as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&taps.buffer),
                taps.offset,
                BackdropInputIndex::Taps as usize,
            );
            command_encoder
                .setFragmentTexture_atIndex(Some(blurred), BackdropInputIndex::Texture as usize);
            command_encoder.drawPrimitives_vertexStart_vertexCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
            );
        }
    }

    /// WAFTMAIL: a texture for a backdrop filter, reused from an earlier frame if one of the
    /// size and kind wasn't used yet in this one.
    fn backdrop_texture(
        &mut self,
        size: MTLSize,
        pixel_format: MTLPixelFormat,
        usage: MTLTextureUsage,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        if let Some(texture) = self.backdrop_textures.iter_mut().find(|texture| {
            !texture.used
                && texture.texture.width() == size.width
                && texture.texture.height() == size.height
                && texture.texture.pixelFormat() == pixel_format
                && texture.texture.usage() == usage
        }) {
            texture.used = true;
            return Ok(texture.texture.clone());
        }
        let descriptor = MTLTextureDescriptor::new();
        // SAFETY: The size is that of a region within the target, which the device supports.
        unsafe {
            descriptor.setWidth(size.width);
            descriptor.setHeight(size.height);
        }
        descriptor.setPixelFormat(pixel_format);
        descriptor.setUsage(usage);
        descriptor.setStorageMode(MTLStorageMode::Private);
        let texture = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("allocating backdrop texture")?;
        self.backdrop_textures.push(BackdropTexture {
            texture: texture.clone(),
            used: true,
        });
        Ok(texture)
    }

    /// WAFTMAIL: the opaque pre-pass for the quads in `quads` only, nearest first.
    fn draw_opaque_quad_range(
        &self,
        quads: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if quads.is_empty() {
            return;
        }
        // The shader draws quad `quad_count - 1 - instance`.
        let quad_count_value = quads.end as u32;
        command_encoder.setRenderPipelineState(&self.opaque_quads_pipeline_state);
        command_encoder.setDepthStencilState(Some(&self.depth_write_state));
        // SAFETY: The scene's quads and the copied count match the shader layouts and slots.
        // Metal retains the buffer, and writer.finish publishes its writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&quad_count_value).cast(),
                mem::size_of_val(&quad_count_value),
                QuadInputIndex::QuadCount as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                quads.len(),
                0,
            );
        }
    }

    fn depth_texture_matching(
        &mut self,
        target: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        if let Some(depth_texture) = &self.depth_texture
            && depth_texture.width() == target.width()
            && depth_texture.height() == target.height()
        {
            return Ok(depth_texture.clone());
        }
        let descriptor = MTLTextureDescriptor::new();
        // SAFETY: The size is the size of an existing render target, which the device supports.
        unsafe {
            descriptor.setWidth(target.width());
            descriptor.setHeight(target.height());
        }
        descriptor.setPixelFormat(MTLPixelFormat::Depth32Float);
        descriptor.setUsage(MTLTextureUsage::RenderTarget);
        // The depth buffer never leaves its render pass, so Apple GPUs can keep
        // it in tile memory without allocating any backing store.
        descriptor.setStorageMode(if self.is_apple_gpu {
            MTLStorageMode::Memoryless
        } else {
            MTLStorageMode::Private
        });
        let depth_texture = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("allocating depth texture")?;
        self.depth_texture = Some(depth_texture.clone());
        Ok(depth_texture)
    }

    fn draw_opaque_quads(
        &self,
        quad_count: usize,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if quad_count == 0 {
            return;
        }
        let quad_count_value = quad_count as u32;

        command_encoder.setRenderPipelineState(&self.opaque_quads_pipeline_state);
        command_encoder.setDepthStencilState(Some(&self.depth_write_state));
        // SAFETY: The scene's quads and the copied count match the shader layouts and slots.
        // Metal retains the buffer, and writer.finish publishes its writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&quad_count_value).cast(),
                mem::size_of_val(&quad_count_value),
                QuadInputIndex::QuadCount as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                quad_count,
                0,
            );
        }
    }

    fn draw_native_views(
        &self,
        native_views: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if native_views.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.native_views_pipeline_state);
        // SAFETY: The SurfaceBounds instances match the shader layout and slot.
        // Metal retains the buffer, and writer.finish publishes its writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.native_views.buffer),
                instance_bindings.native_views.offset,
                SurfaceInputIndex::Surfaces as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                native_views.len(),
                native_views.start,
            );
        }
    }

    fn draw_path_tiles(
        &self,
        tiles: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if tiles.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.path_tiles_pipeline_state);
        // SAFETY: The scene's tile range and its curves and paints match the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.path_tiles.buffer),
                instance_bindings.path_tiles.offset,
                PathTileInputIndex::Tiles as usize,
            );
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.path_paints.buffer),
                instance_bindings.path_paints.offset,
                PathTileInputIndex::Paints as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_tiles.buffer),
                instance_bindings.path_tiles.offset,
                PathTileInputIndex::Tiles as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_curves.buffer),
                instance_bindings.path_curves.offset,
                PathTileInputIndex::Curves as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_paints.buffer),
                instance_bindings.path_paints.offset,
                PathTileInputIndex::Paints as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                tiles.len(),
                tiles.start,
            );
        }
    }

    fn draw_shadows(
        &self,
        shadows: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if shadows.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.shadows_pipeline_state);
        // SAFETY: The scene's shadow range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.shadows.buffer),
                instance_bindings.shadows.offset,
                ShadowInputIndex::Shadows as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.shadows.buffer),
                instance_bindings.shadows.offset,
                ShadowInputIndex::Shadows as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                shadows.len(),
                shadows.start,
            );
        }
    }

    fn draw_quads(
        &self,
        quads: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if quads.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.quads_pipeline_state);
        // SAFETY: The scene's quad range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                quads.len(),
                quads.start,
            );
        }
    }

    fn draw_underlines(
        &self,
        underlines: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if underlines.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.underlines_pipeline_state);
        // SAFETY: The scene's underline range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.underlines.buffer),
                instance_bindings.underlines.offset,
                UnderlineInputIndex::Underlines as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.underlines.buffer),
                instance_bindings.underlines.offset,
                UnderlineInputIndex::Underlines as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                underlines.len(),
                underlines.start,
            );
        }
    }

    fn draw_monochrome_sprites(
        &self,
        texture_id: AtlasTextureId,
        sprites: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if sprites.is_empty() {
            return;
        }

        let Some(texture) = self.sprite_atlas.metal_texture(texture_id) else {
            return;
        };
        let texture_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        command_encoder.setRenderPipelineState(&self.monochrome_sprites_pipeline_state);
        // SAFETY: The scene's sprite range and copied sizes match the shader layouts and slots.
        // Metal retains the buffers and texture, and writer.finish publishes the instance writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.monochrome_sprites.buffer),
                instance_bindings.monochrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&texture_size).cast(),
                mem::size_of_val(&texture_size),
                SpriteInputIndex::AtlasTextureSize as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.monochrome_sprites.buffer),
                instance_bindings.monochrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setFragmentTexture_atIndex(
                Some(&texture),
                SpriteInputIndex::AtlasTexture as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                sprites.len(),
                sprites.start,
            );
        }
    }

    fn draw_polychrome_sprites(
        &self,
        texture_id: AtlasTextureId,
        sprites: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if sprites.is_empty() {
            return;
        }

        let Some(texture) = self.sprite_atlas.metal_texture(texture_id) else {
            return;
        };
        let texture_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        command_encoder.setRenderPipelineState(&self.polychrome_sprites_pipeline_state);
        // SAFETY: The scene's sprite range and copied sizes match the shader layouts and slots.
        // Metal retains the buffers and texture, and writer.finish publishes the instance writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.polychrome_sprites.buffer),
                instance_bindings.polychrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&texture_size).cast(),
                mem::size_of_val(&texture_size),
                SpriteInputIndex::AtlasTextureSize as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.polychrome_sprites.buffer),
                instance_bindings.polychrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setFragmentTexture_atIndex(
                Some(&texture),
                SpriteInputIndex::AtlasTexture as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                sprites.len(),
                sprites.start,
            );
        }
    }

    fn draw_surfaces(
        &mut self,
        surfaces: &[PaintSurface],
        first_surface: usize,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<()> {
        if surfaces.is_empty() {
            return Ok(());
        }

        command_encoder.setRenderPipelineState(&self.surfaces_pipeline_state);
        // SAFETY: The SurfaceBounds instances match the shader layout and slot.
        // Metal retains the buffers, and writer.finish publishes CPU writes before submission.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.surfaces.buffer),
                instance_bindings.surfaces.offset,
                SurfaceInputIndex::Surfaces as usize,
            );
        }

        for (index, surface) in surfaces.iter().enumerate() {
            let image_buffer = &surface.image_buffer;
            let texture_size = size(
                DevicePixels::from(CVPixelBufferGetWidth(image_buffer) as i32),
                DevicePixels::from(CVPixelBufferGetHeight(image_buffer) as i32),
            );

            let pixel_format = CVPixelBufferGetPixelFormatType(image_buffer);
            anyhow::ensure!(
                pixel_format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
                "unsupported surface pixel format: {pixel_format:#x}"
            );

            let plane_texture = |plane, format| -> Result<CFRetained<CVMetalTexture>> {
                let width = CVPixelBufferGetWidthOfPlane(image_buffer, plane);
                let height = CVPixelBufferGetHeightOfPlane(image_buffer, plane);
                let mut texture = ptr::null_mut();
                // SAFETY: The buffer has two planes matching these formats and dimensions, and the output pointer is writable.
                let status = unsafe {
                    CVMetalTextureCache::create_texture_from_image(
                        None,
                        &self.core_video_texture_cache,
                        image_buffer,
                        None,
                        format,
                        width,
                        height,
                        plane,
                        ptr::NonNull::from(&mut texture),
                    )
                };
                anyhow::ensure!(
                    status == kCVReturnSuccess,
                    "creating CoreVideo Metal texture for plane {plane}: status {status}"
                );
                let texture =
                    ptr::NonNull::new(texture).context("retrieving CoreVideo Metal texture")?;
                // SAFETY: The successful create call transfers ownership of this non-null texture.
                Ok(unsafe { CFRetained::from_raw(texture) })
            };
            let y_texture = plane_texture(0, MTLPixelFormat::R8Unorm)?;
            let cb_cr_texture = plane_texture(1, MTLPixelFormat::RG8Unorm)?;
            let y_metal_texture =
                CVMetalTextureGetTexture(&y_texture).context("retrieving luma Metal texture")?;
            let cb_cr_metal_texture = CVMetalTextureGetTexture(&cb_cr_texture)
                .context("retrieving chroma Metal texture")?;

            // SAFETY: The size is copied from a live value, and both planes match their shader texture slots.
            // The frame completion handler retains the CoreVideo wrappers until GPU reads finish.
            unsafe {
                command_encoder.setVertexBytes_length_atIndex(
                    ptr::NonNull::from(&texture_size).cast(),
                    mem::size_of_val(&texture_size),
                    SurfaceInputIndex::TextureSize as usize,
                );
                command_encoder.setFragmentTexture_atIndex(
                    Some(&y_metal_texture),
                    SurfaceInputIndex::YTexture as usize,
                );
                command_encoder.setFragmentTexture_atIndex(
                    Some(&cb_cr_metal_texture),
                    SurfaceInputIndex::CbCrTexture as usize,
                );
            }
            surface_textures.extend([y_texture, cb_cr_texture]);

            // SAFETY: This draws one instance within the uploaded scene's surface range.
            unsafe {
                command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    1,
                    first_surface + index,
                );
            }
        }
        Ok(())
    }
}

fn new_command_encoder_for_texture(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
    depth_texture: &ProtocolObject<dyn MTLTexture>,
    viewport_size: Size<DevicePixels>,
    clear_color: MTLClearColor,
) -> Result<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
    let render_pass_descriptor = MTLRenderPassDescriptor::new();
    // SAFETY: Index zero is within the render pass's color attachment array.
    let color_attachment = unsafe {
        render_pass_descriptor
            .colorAttachments()
            .objectAtIndexedSubscript(0)
    };
    color_attachment.setTexture(Some(texture));
    color_attachment.setStoreAction(MTLStoreAction::Store);
    color_attachment.setLoadAction(MTLLoadAction::Clear);
    color_attachment.setClearColor(clear_color);

    let depth_attachment = render_pass_descriptor.depthAttachment();
    depth_attachment.setTexture(Some(depth_texture));
    depth_attachment.setLoadAction(MTLLoadAction::Clear);
    depth_attachment.setClearDepth(0.0);
    // The depth buffer is only needed within this pass.
    depth_attachment.setStoreAction(MTLStoreAction::DontCare);

    let command_encoder = command_buffer
        .renderCommandEncoderWithDescriptor(&render_pass_descriptor)
        .context("creating render command encoder")?;
    command_encoder.setViewport(MTLViewport {
        originX: 0.0,
        originY: 0.0,
        width: i32::from(viewport_size.width) as f64,
        height: i32::from(viewport_size.height) as f64,
        znear: 0.0,
        zfar: 1.0,
    });
    Ok(command_encoder)
}

/// WAFTMAIL: a render pass on the target for a frame with backdrop filters: it clears the
/// target if `clear` is given, else loads what earlier passes drew, and starts a fresh depth
/// buffer either way.
fn new_backdrop_pass_encoder(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
    depth_texture: &ProtocolObject<dyn MTLTexture>,
    viewport_size: Size<DevicePixels>,
    clear: Option<MTLClearColor>,
) -> Result<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
    let render_pass_descriptor = MTLRenderPassDescriptor::new();
    // SAFETY: Index zero is within the render pass's color attachment array.
    let color_attachment = unsafe {
        render_pass_descriptor
            .colorAttachments()
            .objectAtIndexedSubscript(0)
    };
    color_attachment.setTexture(Some(texture));
    color_attachment.setStoreAction(MTLStoreAction::Store);
    match clear {
        Some(clear_color) => {
            color_attachment.setLoadAction(MTLLoadAction::Clear);
            color_attachment.setClearColor(clear_color);
        }
        None => color_attachment.setLoadAction(MTLLoadAction::Load),
    }

    let depth_attachment = render_pass_descriptor.depthAttachment();
    depth_attachment.setTexture(Some(depth_texture));
    depth_attachment.setLoadAction(MTLLoadAction::Clear);
    depth_attachment.setClearDepth(0.0);
    depth_attachment.setStoreAction(MTLStoreAction::DontCare);

    let command_encoder = command_buffer
        .renderCommandEncoderWithDescriptor(&render_pass_descriptor)
        .context("creating render command encoder")?;
    command_encoder.setViewport(MTLViewport {
        originX: 0.0,
        originY: 0.0,
        width: i32::from(viewport_size.width) as f64,
        height: i32::from(viewport_size.height) as f64,
        znear: 0.0,
        zfar: 1.0,
    });
    Ok(command_encoder)
}

/// WAFTMAIL: whether layers' drawables are framebuffer-only when no backdrop filter needs to
/// read them. Debug builds with `test-support` read them for screenshots.
fn framebuffer_only_by_default() -> bool {
    !cfg!(all(feature = "test-support", debug_assertions))
}

/// WAFTMAIL: the scene's backdrop filters that show in a target of this size, with the region
/// of the target each samples. None if the target can't be read.
fn backdrop_work(
    scene: &Scene,
    target: &ProtocolObject<dyn MTLTexture>,
    viewport_size: Size<DevicePixels>,
) -> Vec<BackdropWork> {
    if scene.backdrops.is_empty() || target.isFramebufferOnly() {
        return Vec::new();
    }
    let width = viewport_size.width.0 as f32;
    let height = viewport_size.height.0 as f32;
    scene
        .backdrops
        .iter()
        .filter_map(|backdrop| {
            let bounds = backdrop.bounds;
            if bounds.intersect(&backdrop.content_mask.bounds).is_empty() {
                return None;
            }
            // The pixels whose centres lie within the bounds, as the rasterizer covers them.
            let left = (bounds.origin.x.0 - 0.5).ceil().max(0.);
            let top = (bounds.origin.y.0 - 0.5).ceil().max(0.);
            let right = (bounds.origin.x.0 + bounds.size.width.0 - 0.5)
                .ceil()
                .min(width);
            let bottom = (bounds.origin.y.0 + bounds.size.height.0 - 0.5)
                .ceil()
                .min(height);
            if !(right > left && bottom > top) {
                return None;
            }
            let region = PixelRegion {
                origin: MTLOrigin {
                    x: left as usize,
                    y: top as usize,
                    z: 0,
                },
                size: MTLSize {
                    width: (right - left) as usize,
                    height: (bottom - top) as usize,
                    depth: 1,
                },
            };
            Some(BackdropWork {
                backdrop: *backdrop,
                region,
                instance: BackdropInstance {
                    bounds,
                    content_mask: backdrop.content_mask,
                    corner_radii: backdrop.corner_radii,
                    region: Bounds {
                        origin: point(ScaledPixels(left), ScaledPixels(top)),
                        size: size(ScaledPixels(right - left), ScaledPixels(bottom - top)),
                    },
                    saturation: backdrop.saturation,
                    opacity: backdrop.opacity.min(1.),
                    tap_count: 0,
                    source_over: backdrop.root_order.is_some() as u32,
                    downsample: 1,
                },
                taps: None,
                blurred: None,
            })
        })
        .collect()
}

/// WAFTMAIL: how much narrower, in device pixels, WebKit's backdrop blur on macOS is than CSS
/// says (`blur()`'s length times the scale factor). Fitted to WebKit's rendering of the scene
/// of `scripts/compare-backdrop-filter.sh`: its `blur(4px)` matches a Gaussian of 3.75 device
/// pixels at 1x and 7.75 at 2x (page zoom), and `blur(22px)` is as close at 21.75 as at 22.
const WEBKIT_BLUR_NARROWING: f32 = 0.25;

/// WAFTMAIL: writes each backdrop's blur taps (`gaussian_taps`) to the instance buffer.
fn write_backdrop_taps(
    backdrops: &mut [BackdropWork],
    writer: &mut InstanceBufferWriter,
) -> Result<()> {
    let mut taps = Vec::new();
    for work in backdrops {
        taps.clear();
        let sigma = (work.backdrop.blur_radius.0 - WEBKIT_BLUR_NARROWING).max(0.);
        let (downsample, sigma) = backdrop_downsampling(sigma);
        work.instance.downsample = downsample;
        gaussian_taps(sigma, &mut taps);
        work.instance.tap_count = taps.len() as u32;
        work.taps = Some(writer.write(&taps)?);
    }
    Ok(())
}

/// WAFTMAIL: how much a blur with standard deviation `sigma` (device pixels) is downsampled
/// (1 for not at all), and its standard deviation at that resolution. A blur at least six
/// pixels wide is taken at a power-of-two fraction of the resolution, up to an eighth, where
/// it is still at least three texels wide; box-averaging down and scaling back up blur a
/// little themselves, which is taken off. (Compared with WebKit, this is as close as the
/// full-resolution blur; see WAFTMAIL-PATCHES.md.)
fn backdrop_downsampling(sigma: f32) -> (u32, f32) {
    let mut factor = 1u32;
    while factor < 8 && sigma / (factor * 2) as f32 >= 3. {
        factor *= 2;
    }
    if factor == 1 {
        return (1, sigma);
    }
    let factor_f = factor as f32;
    // The variances of averaging `factor` pixels and of interpolating between texels
    // `factor` pixels apart (averaged over where between them a pixel lies).
    let box_variance = (factor_f * factor_f - 1.) / 12.;
    let interpolation_variance = factor_f * factor_f / 6.;
    let variance = (sigma * sigma - box_variance - interpolation_variance).max(0.);
    (factor, variance.sqrt() / factor_f)
}

/// WAFTMAIL: the taps of a Gaussian with standard deviation `sigma` (device pixels), out to
/// three standard deviations, in pairs of neighbouring texels the shaders fetch at once:
/// `[offset of the first, its weight, the second's weight, 0]`. The weights aren't
/// normalized: the shaders divide by the weight of what they sample.
fn gaussian_taps(sigma: f32, taps: &mut Vec<[f32; 4]>) {
    if !(sigma >= 0.25) {
        taps.push([0., 1., 0., 0.]);
        return;
    }
    let radius = (sigma * 3.).ceil() as i32;
    let weight = |offset: i32| (-((offset * offset) as f32) / (2. * sigma * sigma)).exp();
    let mut offset = -radius;
    while offset <= radius {
        let second = if offset < radius {
            weight(offset + 1)
        } else {
            0.
        };
        taps.push([offset as f32, weight(offset), second, 0.]);
        offset += 2;
    }
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
fn read_texture_to_image(texture: &ProtocolObject<dyn MTLTexture>) -> Result<RgbaImage> {
    let width = texture.width() as u32;
    let height = texture.height() as u32;
    let bytes_per_row = width as usize * 4;
    let mut pixels = vec![0u8; height as usize * bytes_per_row];

    let region = MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width: width as usize,
            height: height as usize,
            depth: 1,
        },
    };
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            ptr::NonNull::from(pixels.as_mut_slice()).cast(),
            bytes_per_row,
            region,
            0,
        );
    }

    // Convert BGRA to RGBA (swap B and R channels)
    for chunk in pixels.chunks_exact_mut(4) {
        chunk.swap(0, 2);
    }

    RgbaImage::from_raw(width, height, pixels).context("creating RGBA image from pixel data")
}

fn build_pipeline_state(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
    label: &str,
    vertex_fn_name: &str,
    fragment_fn_name: &str,
    pixel_format: MTLPixelFormat,
    blending: bool,
) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>> {
    let vertex_fn = library
        .newFunctionWithName(&NSString::from_str(vertex_fn_name))
        .with_context(|| format!("locating vertex function {vertex_fn_name}"))?;
    let fragment_fn = library
        .newFunctionWithName(&NSString::from_str(fragment_fn_name))
        .with_context(|| format!("locating fragment function {fragment_fn_name}"))?;

    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setLabel(Some(&NSString::from_str(label)));
    descriptor.setVertexFunction(Some(vertex_fn.as_ref()));
    descriptor.setFragmentFunction(Some(fragment_fn.as_ref()));
    // SAFETY: Index zero is within the pipeline's color attachment array.
    let color_attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color_attachment.setPixelFormat(pixel_format);
    color_attachment.setBlendingEnabled(blending);
    color_attachment.setRgbBlendOperation(MTLBlendOperation::Add);
    color_attachment.setAlphaBlendOperation(MTLBlendOperation::Add);
    color_attachment.setSourceRGBBlendFactor(MTLBlendFactor::SourceAlpha);
    color_attachment.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    color_attachment.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    color_attachment.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    descriptor.setDepthAttachmentPixelFormat(MTLPixelFormat::Depth32Float);

    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .with_context(|| format!("creating {label} render pipeline"))
}

/// WAFTMAIL: a step of filtering a backdrop (downsampling it, or blurring it one way), into
/// a half-float texture (so that the next step doesn't blur 8-bit steps).
fn build_backdrop_pass_pipeline_state(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
    fragment_fn_name: &str,
) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>> {
    let vertex_fn = library
        .newFunctionWithName(&NSString::from_str("backdrop_blur_vertex"))
        .context("locating vertex function backdrop_blur_vertex")?;
    let fragment_fn = library
        .newFunctionWithName(&NSString::from_str(fragment_fn_name))
        .with_context(|| format!("locating fragment function {fragment_fn_name}"))?;
    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setLabel(Some(&NSString::from_str(fragment_fn_name)));
    descriptor.setVertexFunction(Some(vertex_fn.as_ref()));
    descriptor.setFragmentFunction(Some(fragment_fn.as_ref()));
    // SAFETY: Index zero is within the pipeline's color attachment array.
    let color_attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color_attachment.setPixelFormat(MTLPixelFormat::RGBA16Float);
    color_attachment.setBlendingEnabled(false);
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .with_context(|| format!("creating {fragment_fn_name} render pipeline"))
}

/// WAFTMAIL: draws a backdrop filter back into the target. Dual-source blending makes the
/// target `color + target * (1 - coverage)`: the filtered backdrop, which is premultiplied,
/// replaces what is beneath it where the element covers the pixel.
fn build_backdrop_composite_pipeline_state(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>> {
    let vertex_fn = library
        .newFunctionWithName(&NSString::from_str("backdrop_composite_vertex"))
        .context("locating vertex function backdrop_composite_vertex")?;
    let fragment_fn = library
        .newFunctionWithName(&NSString::from_str("backdrop_composite_fragment"))
        .context("locating fragment function backdrop_composite_fragment")?;
    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setLabel(Some(&NSString::from_str("backdrop_composite")));
    descriptor.setVertexFunction(Some(vertex_fn.as_ref()));
    descriptor.setFragmentFunction(Some(fragment_fn.as_ref()));
    // SAFETY: Index zero is within the pipeline's color attachment array.
    let color_attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color_attachment.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    color_attachment.setBlendingEnabled(true);
    color_attachment.setRgbBlendOperation(MTLBlendOperation::Add);
    color_attachment.setAlphaBlendOperation(MTLBlendOperation::Add);
    color_attachment.setSourceRGBBlendFactor(MTLBlendFactor::One);
    color_attachment.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    color_attachment.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSource1Color);
    color_attachment.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSource1Alpha);
    descriptor.setDepthAttachmentPixelFormat(MTLPixelFormat::Depth32Float);
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .context("creating backdrop_composite render pipeline")
}

fn build_depth_stencil_state(
    device: &ProtocolObject<dyn MTLDevice>,
    write_depth: bool,
) -> Result<Retained<ProtocolObject<dyn MTLDepthStencilState>>> {
    let descriptor = MTLDepthStencilDescriptor::new();
    descriptor.setDepthCompareFunction(MTLCompareFunction::Greater);
    descriptor.setDepthWriteEnabled(write_depth);
    device
        .newDepthStencilStateWithDescriptor(&descriptor)
        .context("creating depth stencil state")
}

/// WAFTMAIL: how far `draw_batch` has drawn: quads, which set the depth of what follows, and
/// path tiles, which paths index.
#[derive(Default)]
struct BatchCursors {
    quads: u32,
    path_tiles: usize,
}

impl BatchCursors {
    /// Moves past `batch` without drawing it.
    fn skip(&mut self, scene: &Scene, batch: &PrimitiveBatch) {
        match batch {
            PrimitiveBatch::Quads(range) => self.quads += range.len() as u32,
            PrimitiveBatch::Paths(range) => {
                self.path_tiles += scene.paths[range.clone()]
                    .iter()
                    .map(PaintedPath::tile_count)
                    .sum::<usize>()
            }
            _ => {}
        }
    }
}

/// WAFTMAIL: what happens to a backdrop filter at its orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum BackdropEvent {
    /// Copied and blurred horizontally, between passes.
    Sample,
    /// Blurred vertically and drawn back.
    Draw,
}

/// WAFTMAIL: a region of the target in whole pixels.
#[derive(Clone, Copy)]
struct PixelRegion {
    origin: MTLOrigin,
    size: MTLSize,
}

/// WAFTMAIL: a backdrop filter being drawn in this frame.
struct BackdropWork {
    backdrop: Backdrop,
    /// The pixels it samples: its bounds within the target.
    region: PixelRegion,
    instance: BackdropInstance,
    /// Its blur taps in the instance buffer.
    taps: Option<InstanceBinding>,
    /// Its region blurred horizontally, once sampled.
    blurred: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
}

/// WAFTMAIL: a texture backdrop filters copy or blur into.
struct BackdropTexture {
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
    /// Whether a backdrop uses it in the frame being drawn.
    used: bool,
}

#[derive(Clone)]
struct InstanceBinding {
    buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    offset: usize,
}

struct InstanceBindings {
    quads: InstanceBinding,
    path_tiles: InstanceBinding,
    path_curves: InstanceBinding,
    path_paints: InstanceBinding,
    shadows: InstanceBinding,
    underlines: InstanceBinding,
    monochrome_sprites: InstanceBinding,
    polychrome_sprites: InstanceBinding,
    surfaces: InstanceBinding,
    native_views: InstanceBinding,
}

fn write_instances(scene: &Scene, writer: &mut InstanceBufferWriter) -> Result<InstanceBindings> {
    let mut path_paints = Vec::with_capacity(scene.paths.len());
    let mut path_curves = Vec::new();
    let mut path_tiles = Vec::new();
    for path in &scene.paths {
        path.append_to(&mut path_paints, &mut path_curves, &mut path_tiles);
    }
    Ok(InstanceBindings {
        quads: writer.write(&scene.quads)?,
        path_tiles: writer.write(&path_tiles)?,
        path_curves: writer.write(&path_curves)?,
        path_paints: writer.write(&path_paints)?,
        shadows: writer.write(&scene.shadows)?,
        underlines: writer.write(&scene.underlines)?,
        monochrome_sprites: writer.write(&scene.monochrome_sprites)?,
        polychrome_sprites: writer.write(&scene.polychrome_sprites)?,
        surfaces: writer.write_iter(scene.surfaces.iter().map(|surface| SurfaceBounds {
            bounds: surface.bounds,
            content_mask: surface.content_mask,
        }))?,
        native_views: writer.write_iter(scene.native_views.iter().map(|native_view| {
            SurfaceBounds {
                bounds: native_view.bounds,
                content_mask: native_view.content_mask,
            }
        }))?,
    })
}

struct InstanceBufferWriter {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    pool: Arc<Mutex<InstanceBufferPool>>,
    unified_memory: bool,
    filled: Vec<(InstanceBuffer, usize)>,
    current: InstanceBuffer,
    offset: usize,
}

impl InstanceBufferWriter {
    fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        pool: &Arc<Mutex<InstanceBufferPool>>,
        unified_memory: bool,
    ) -> Result<Self> {
        let current = pool.lock().acquire(device, unified_memory)?;
        Ok(Self {
            device: device.retain(),
            pool: pool.clone(),
            unified_memory,
            filled: Vec::new(),
            current,
            offset: 0,
        })
    }

    fn allocate<T>(&mut self, count: usize) -> Result<(InstanceBinding, &mut [MaybeUninit<T>])> {
        let size = mem::size_of::<T>() * count;
        let mut offset = self.offset.next_multiple_of(INSTANCE_BUFFER_ALIGNMENT);
        if offset + size > self.current.size {
            self.grow(size)?;
            offset = 0;
        }
        self.offset = offset + size;

        let binding = InstanceBinding {
            buffer: self.current.metal_buffer.clone(),
            offset,
        };
        // SAFETY: The aligned reservation lies within this frame's exclusively owned buffer and does not overlap prior writes.
        let values = unsafe {
            let start = self
                .current
                .metal_buffer
                .contents()
                .as_ptr()
                .cast::<u8>()
                .add(offset);
            slice::from_raw_parts_mut(start.cast::<MaybeUninit<T>>(), count)
        };
        Ok((binding, values))
    }

    fn write<T>(&mut self, values: &[T]) -> Result<InstanceBinding> {
        let (binding, destination) = self.allocate::<T>(values.len())?;
        // SAFETY: The disjoint source and destination hold the same number of T values, and the destination stays MaybeUninit.
        unsafe {
            ptr::copy_nonoverlapping(
                values.as_ptr(),
                destination.as_mut_ptr().cast::<T>(),
                values.len(),
            );
        }
        Ok(binding)
    }

    fn write_iter<T>(
        &mut self,
        values: impl ExactSizeIterator<Item = T>,
    ) -> Result<InstanceBinding> {
        let (binding, destination) = self.allocate::<T>(values.len())?;
        for (slot, value) in destination.iter_mut().zip(values) {
            slot.write(value);
        }
        Ok(binding)
    }

    fn grow(&mut self, required: usize) -> Result<()> {
        let mut pool = self.pool.lock();
        let buffer_size = (pool.buffer_size * 2)
            .max(required.next_power_of_two())
            .min(MAX_INSTANCE_BUFFER_SIZE);
        anyhow::ensure!(
            buffer_size >= required,
            "instance buffer needs {required} bytes, above the maximum of {MAX_INSTANCE_BUFFER_SIZE}"
        );
        anyhow::ensure!(
            buffer_size > self.current.size,
            "frame instance data exceeds the {MAX_INSTANCE_BUFFER_SIZE}-byte maximum"
        );
        if buffer_size != pool.buffer_size {
            log::info!("increased instance buffer size to {buffer_size}");
            pool.reset(buffer_size);
        }
        let buffer = pool.acquire(&self.device, self.unified_memory)?;
        drop(pool);

        let filled = mem::replace(&mut self.current, buffer);
        self.filled.push((filled, self.offset));
        self.offset = 0;
        Ok(())
    }

    fn finish(self) -> InstanceBuffer {
        let Self {
            unified_memory,
            filled,
            current,
            offset,
            ..
        } = self;

        if !unified_memory {
            for (buffer, written) in &filled {
                if *written == 0 {
                    continue;
                }
                buffer.metal_buffer.didModifyRange(NSRange {
                    location: 0,
                    length: *written,
                });
            }
            if offset > 0 {
                current.metal_buffer.didModifyRange(NSRange {
                    location: 0,
                    length: offset,
                });
            }
        }

        // Metal retains encoded resources until the command buffer completes.
        // Only the final, largest buffer is worth keeping in the pool.
        drop(filled);
        current
    }
}

/// Vertex buffer slots bound once per render pass and shared by every
/// pipeline. Each primitive's own slots start after these.
#[repr(C)]
enum GlobalInputIndex {
    ViewportSize = 0,
    DepthScale = 1,
}

#[repr(C)]
enum ShadowInputIndex {
    Shadows = 2,
}

#[repr(C)]
enum QuadInputIndex {
    Quads = 2,
    QuadCount = 3,
}

#[repr(C)]
enum UnderlineInputIndex {
    Underlines = 2,
}

#[repr(C)]
enum SpriteInputIndex {
    Sprites = 2,
    AtlasTextureSize = 3,
    AtlasTexture = 4,
}

#[repr(C)]
enum SurfaceInputIndex {
    Surfaces = 2,
    TextureSize = 3,
    YTexture = 4,
    CbCrTexture = 5,
}

#[repr(C)]
enum PathTileInputIndex {
    Tiles = 2,
    Curves = 3,
    Paints = 4,
}

/// WAFTMAIL: slots of the backdrop filter shaders, after the global ones.
#[repr(C)]
enum BackdropInputIndex {
    Backdrop = 2,
    Taps = 3,
    Texture = 4,
}

/// WAFTMAIL: a backdrop filter as its shaders read it.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BackdropInstance {
    /// The element's border box.
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    /// The pixels the backdrop samples, whose copy the shaders read.
    pub region: Bounds<ScaledPixels>,
    pub saturation: f32,
    pub opacity: f32,
    /// The number of blur taps (pairs of texels).
    pub tap_count: u32,
    /// Whether the filtered backdrop is drawn over what is beneath it rather than replacing
    /// it: a backdrop within a Backdrop Root (`Backdrop::root_order`).
    pub source_over: u32,
    /// The fraction of the resolution the blur is taken at: 1 (full), 2 (half), 4 or 8.
    pub downsample: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct SurfaceBounds {
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
pub struct MetalHeadlessRenderer {
    renderer: MetalRenderer,
    /// Frames submitted by `render_scene` whose GPU time hasn't been read yet,
    /// in submission order.
    #[cfg(feature = "bench-support")]
    pending_frames: VecDeque<Retained<ProtocolObject<dyn MTLCommandBuffer>>>,
    #[cfg(feature = "bench-support")]
    gpu_frame_times: Vec<std::time::Duration>,
}

#[cfg(feature = "bench-support")]
impl MetalHeadlessRenderer {
    /// Reads the GPU time of each pending frame that has finished, so the
    /// pending queue doesn't keep growing across a long measurement.
    fn collect_completed_frames(&mut self) -> Result<()> {
        while let Some(command_buffer) = self.pending_frames.front() {
            match command_buffer.status() {
                MTLCommandBufferStatus::Completed => {
                    let start = command_buffer.GPUStartTime();
                    let end = command_buffer.GPUEndTime();
                    // Metal leaves GPUStartTime at 0.0 when GPU timing data is unavailable.
                    if start > 0.0 && end >= start {
                        self.gpu_frame_times
                            .push(std::time::Duration::from_secs_f64(end - start));
                    }
                }
                MTLCommandBufferStatus::Error => {
                    let error = command_buffer
                        .error()
                        .map(|error| error.to_string())
                        .unwrap_or_default();
                    self.pending_frames.pop_front();
                    anyhow::bail!("Metal command buffer failed: {error}");
                }
                _ => break,
            }
            self.pending_frames.pop_front();
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
impl MetalHeadlessRenderer {
    pub fn new() -> Result<Self> {
        let instance_buffer_pool = Arc::new(Mutex::new(InstanceBufferPool::default()));
        let renderer = MetalRenderer::new_headless(instance_buffer_pool)?;
        Ok(Self {
            renderer,
            #[cfg(feature = "bench-support")]
            pending_frames: VecDeque::new(),
            #[cfg(feature = "bench-support")]
            gpu_frame_times: Vec::new(),
        })
    }
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
impl gpui::PlatformHeadlessRenderer for MetalHeadlessRenderer {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> anyhow::Result<image::RgbaImage> {
        self.renderer.render_scene_to_image(scene, size)
    }

    fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> anyhow::Result<()> {
        let command_buffer = self.renderer.render_scene(scene, size)?;
        #[cfg(feature = "bench-support")]
        {
            self.pending_frames.push_back(command_buffer);
            self.collect_completed_frames()?;
        }
        #[cfg(not(feature = "bench-support"))]
        drop(command_buffer);
        Ok(())
    }

    fn sprite_atlas(&self) -> Arc<dyn gpui::PlatformAtlas> {
        self.renderer.sprite_atlas().clone()
    }

    #[cfg(feature = "bench-support")]
    fn take_gpu_stats(&mut self) -> Result<gpui::GpuStats> {
        for command_buffer in &self.pending_frames {
            command_buffer.waitUntilCompleted();
        }
        self.collect_completed_frames()?;
        Ok(gpui::GpuStats {
            frame_times: mem::take(&mut self.gpu_frame_times),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Point;
    use objc2_core_foundation::{CFDictionary, CFType};
    use objc2_core_video::{
        CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
        CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
        CVPixelBufferUnlockBaseAddress, kCVPixelBufferIOSurfacePropertiesKey,
    };

    #[cfg(feature = "bench-support")]
    #[test]
    fn headless_renderer_times_each_rendered_frame_on_the_gpu() -> Result<()> {
        use gpui::PlatformHeadlessRenderer as _;

        let bounds = Bounds {
            origin: Point::default(),
            size: size(ScaledPixels(32.0), ScaledPixels(32.0)),
        };
        let mut scene = Scene::default();
        scene.insert_primitive(gpui::Quad {
            bounds,
            content_mask: ContentMask { bounds },
            background: gpui::red().into(),
            ..Default::default()
        });
        scene.finish();

        let mut renderer = MetalHeadlessRenderer::new()?;
        for _ in 0..3 {
            renderer.render_scene(&scene, size(DevicePixels(32), DevicePixels(32)))?;
        }
        renderer.render_scene_to_image(&scene, size(DevicePixels(32), DevicePixels(32)))?;

        assert_eq!(renderer.take_gpu_stats()?.frame_times.len(), 3);
        assert!(renderer.take_gpu_stats()?.frame_times.is_empty());
        Ok(())
    }

    #[test]
    fn render_to_image_rejects_zero_sized_layer() -> Result<()> {
        let mut renderer = MetalRenderer::new(Default::default(), false, false)?;
        for (width, height) in [(0, 0), (0, 64), (64, 0)] {
            renderer.update_drawable_size(size(DevicePixels(width), DevicePixels(height)));
            assert!(renderer.render_to_image(&Scene::default()).is_err());
        }
        Ok(())
    }

    #[test]
    fn render_core_video_surface() {
        let surface_properties_key = unsafe { kCVPixelBufferIOSurfacePropertiesKey };
        let attributes = CFDictionary::from_slices(
            &[surface_properties_key],
            &[&*CFDictionary::<CFType, CFType>::empty()],
        );
        let mut image_buffer = ptr::null_mut();
        assert_eq!(
            unsafe {
                CVPixelBufferCreate(
                    None,
                    16,
                    16,
                    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
                    Some(attributes.as_opaque()),
                    ptr::NonNull::from(&mut image_buffer),
                )
            },
            kCVReturnSuccess
        );
        let image_buffer = ptr::NonNull::new(image_buffer).unwrap();
        let image_buffer = unsafe { CFRetained::from_raw(image_buffer) };
        unsafe {
            assert_eq!(
                CVPixelBufferLockBaseAddress(&image_buffer, CVPixelBufferLockFlags::empty()),
                kCVReturnSuccess
            );
            for plane in 0..2 {
                let bytes = CVPixelBufferGetBaseAddressOfPlane(&image_buffer, plane).cast::<u8>();
                let length = CVPixelBufferGetBytesPerRowOfPlane(&image_buffer, plane)
                    * CVPixelBufferGetHeightOfPlane(&image_buffer, plane);
                slice::from_raw_parts_mut(bytes, length).fill(128);
            }
            assert_eq!(
                CVPixelBufferUnlockBaseAddress(&image_buffer, CVPixelBufferLockFlags::empty()),
                kCVReturnSuccess
            );
        }

        let bounds = Bounds {
            origin: Point::default(),
            size: size(ScaledPixels(16.0), ScaledPixels(16.0)),
        };
        let mut scene = Scene::default();
        scene.insert_primitive(PaintSurface {
            order: 0,
            bounds,
            content_mask: ContentMask { bounds },
            image_buffer: image_buffer.clone(),
        });
        drop(image_buffer);
        scene.finish();

        let mut renderer =
            MetalRenderer::new_headless(Arc::new(Mutex::new(InstanceBufferPool::default())))
                .unwrap();
        let image = renderer
            .render_scene_to_image(&scene, size(DevicePixels(16), DevicePixels(16)))
            .unwrap();
        for image::Rgba([red, green, blue, alpha]) in image.pixels() {
            assert!(red.abs_diff(128) <= 2);
            assert!(green.abs_diff(128) <= 2);
            assert!(blue.abs_diff(128) <= 2);
            assert_eq!(*alpha, 255);
        }

        let descriptor = MTLTextureDescriptor::new();
        unsafe {
            descriptor.setWidth(16);
            descriptor.setHeight(16);
        }
        descriptor.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        descriptor.setUsage(MTLTextureUsage::RenderTarget);
        let uses_shared_storage = cfg!(target_os = "ios") || renderer.is_apple_gpu;
        descriptor.setStorageMode(if uses_shared_storage {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        });
        let target_texture = renderer
            .device
            .newTextureWithDescriptor(&descriptor)
            .unwrap();
        let command_buffer = renderer
            .render_frame(
                &scene,
                &target_texture,
                size(DevicePixels(16), DevicePixels(16)),
            )
            .unwrap();
        if !uses_shared_storage {
            let blit = command_buffer.blitCommandEncoder().unwrap();
            blit.synchronizeResource(ProtocolObject::from_ref(&*target_texture));
            blit.endEncoding();
        }
        drop(scene);
        drop(renderer);
        command_buffer.commit();
        command_buffer.waitUntilCompleted();
        assert_eq!(command_buffer.status(), MTLCommandBufferStatus::Completed);
        assert_eq!(read_texture_to_image(&target_texture).unwrap(), image);
    }

    // WAFTMAIL: backdrop filters.

    fn device_bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(y)),
            size: size(ScaledPixels(width), ScaledPixels(height)),
        }
    }

    fn solid_quad(bounds: Bounds<ScaledPixels>, color: u32) -> gpui::Quad {
        gpui::Quad {
            bounds,
            content_mask: ContentMask { bounds },
            background: gpui::Hsla::from(gpui::rgb(color)).into(),
            ..Default::default()
        }
    }

    fn backdrop(bounds: Bounds<ScaledPixels>, blur: f32, saturation: f32) -> Backdrop {
        Backdrop {
            order: 0,
            composite_order: 0,
            bounds,
            content_mask: ContentMask {
                bounds: device_bounds(-1000., -1000., 3000., 3000.),
            },
            corner_radii: Corners::default(),
            blur_radius: ScaledPixels(blur),
            saturation,
            opacity: 1.,
            root_order: None,
        }
    }

    fn render(width: i32, height: i32, paint: impl FnOnce(&mut Scene)) -> RgbaImage {
        let mut scene = Scene::default();
        paint(&mut scene);
        scene.finish();
        let pool = Arc::new(Mutex::new(InstanceBufferPool::default()));
        let mut renderer = MetalRenderer::new_headless(pool).unwrap();
        renderer
            .render_scene_to_image(&scene, size(DevicePixels(width), DevicePixels(height)))
            .unwrap()
    }

    fn rgb_at(image: &RgbaImage, x: u32, y: u32) -> [i32; 3] {
        let pixel = image.get_pixel(x, y).0;
        [pixel[0] as i32, pixel[1] as i32, pixel[2] as i32]
    }

    fn assert_near(actual: [i32; 3], expected: [i32; 3], tolerance: i32, what: &str) {
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, e)| (a - e).abs() <= tolerance),
            "{what}: {actual:?}, expected {expected:?} within {tolerance}"
        );
    }

    #[test]
    fn gaussian_taps_pair_texels_out_to_three_sigma() {
        let mut taps = Vec::new();
        gaussian_taps(0., &mut taps);
        assert_eq!(taps, [[0., 1., 0., 0.]]);

        taps.clear();
        gaussian_taps(4., &mut taps);
        // Offsets -12..=12 in pairs: 13 taps, the last with no second texel.
        assert_eq!(taps.len(), 13);
        assert_eq!(taps[0][0], -12.);
        assert_eq!(taps[12], [12., taps[12][1], 0., 0.]);
        let weights: Vec<f32> = taps
            .iter()
            .flat_map(|tap| [tap[1], tap[2]])
            .take(25)
            .collect();
        for offset in 0..25 {
            assert!((weights[offset] - weights[24 - offset]).abs() < 1e-6);
        }
        assert_eq!(weights[12], 1.);
    }

    #[test]
    fn backdrop_orders_wrap_what_its_element_paints_under_it() {
        let mut scene = Scene::default();
        let below = device_bounds(0., 0., 64., 64.);
        let element = device_bounds(16., 16., 32., 32.);
        scene.insert_primitive(solid_quad(below, 0x000000));
        scene.start_backdrop(backdrop(element, 4., 1.));
        // What the element paints under its backdrop, as its drop shadows.
        scene.insert_primitive(solid_quad(device_bounds(12., 12., 40., 40.), 0x00ff00));
        scene.end_backdrop();
        scene.insert_primitive(solid_quad(element, 0xffffff));
        scene.end_backdrop_root();
        // A backdrop that changes nothing isn't kept.
        scene.start_backdrop(backdrop(element, 0., 1.));
        scene.end_backdrop();
        scene.end_backdrop_root();
        scene.finish();

        assert_eq!(scene.backdrops.len(), 1);
        let backdrop = scene.backdrops[0];
        let order = |color: u32| {
            let background: gpui::Background = gpui::Hsla::from(gpui::rgb(color)).into();
            scene
                .quads
                .iter()
                .find(|quad| quad.background == background)
                .unwrap()
                .order
        };
        assert!(order(0x000000) < backdrop.order);
        assert!(backdrop.order <= order(0x00ff00));
        assert!(order(0x00ff00) < backdrop.composite_order);
        assert!(backdrop.composite_order <= order(0xffffff));
    }

    #[test]
    fn a_plain_frame_releases_backdrop_textures_and_a_new_sheet_can_blur_again() {
        let pool = Arc::new(Mutex::new(InstanceBufferPool::default()));
        let mut renderer = MetalRenderer::new_headless(pool).unwrap();
        for blurred in [true, false, true] {
            let mut scene = Scene::default();
            scene.insert_primitive(solid_quad(device_bounds(0., 0., 32., 32.), 0x000000));
            scene.insert_primitive(solid_quad(device_bounds(32., 0., 32., 32.), 0xffffff));
            if blurred {
                scene.start_backdrop(backdrop(device_bounds(0., 0., 64., 32.), 4., 1.));
                scene.end_backdrop();
                scene.end_backdrop_root();
            }
            scene.finish();
            let image = renderer
                .render_scene_to_image(&scene, size(DevicePixels(64), DevicePixels(32)))
                .unwrap();
            assert_eq!(renderer.backdrop_textures.is_empty(), !blurred);
            assert_near(rgb_at(&image, 31, 16), [if blurred { 115 } else { 0 }; 3], 6, "sheet edge");
        }
    }

    #[test]
    fn backdrop_blurs_only_what_was_painted_beneath_it() {
        let image = render(64, 32, |scene| {
            scene.insert_primitive(solid_quad(device_bounds(0., 0., 32., 32.), 0x000000));
            scene.insert_primitive(solid_quad(device_bounds(32., 0., 32., 32.), 0xffffff));
            scene.start_backdrop(backdrop(device_bounds(0., 0., 64., 32.), 4., 1.));
            scene.end_backdrop();
            scene.end_backdrop_root();
            // Opaque, and painted later: it covers the backdrop and isn't blurred into it.
            scene.insert_primitive(solid_quad(device_bounds(8., 12., 8., 8.), 0xff0000));
        });
        // A Gaussian of 4 pixels across the edge at x = 32: 45% and 55% of the way up.
        assert_near(rgb_at(&image, 31, 16), [115; 3], 6, "left of the edge");
        assert_near(rgb_at(&image, 32, 16), [140; 3], 6, "right of the edge");
        // Far from the edge, even next to the target's edges, nothing changes.
        assert_near(rgb_at(&image, 1, 1), [0; 3], 2, "black side");
        assert_near(rgb_at(&image, 62, 30), [255; 3], 2, "white side");
        assert_near(rgb_at(&image, 12, 16), [255, 0, 0], 1, "quad painted later");
        for (x, y) in [(5, 16), (18, 16), (12, 9), (12, 22)] {
            let [red, green, blue] = rgb_at(&image, x, y);
            assert!(
                (red - green).abs() <= 1 && (green - blue).abs() <= 1,
                "red bled into the backdrop at ({x}, {y}): {:?}",
                [red, green, blue]
            );
        }
    }

    #[test]
    fn wide_backdrop_blurs_are_downsampled_and_still_gaussian() {
        assert_eq!(backdrop_downsampling(5.75), (1, 5.75));
        assert_eq!(backdrop_downsampling(7.75).0, 2);
        assert_eq!(backdrop_downsampling(21.75).0, 4);
        assert_eq!(backdrop_downsampling(43.75).0, 8);
        assert_eq!(backdrop_downsampling(200.).0, 8);

        // Black then white, blurred by 24 (an eighth of a block over the target's width, which
        // isn't a whole number of blocks): it matches the exact Gaussian, which only samples
        // inside the target.
        let (width, height) = (130, 24);
        let image = render(width, height, |scene| {
            scene.insert_primitive(solid_quad(device_bounds(0., 0., 61., 24.), 0x000000));
            scene.insert_primitive(solid_quad(device_bounds(61., 0., 69., 24.), 0xffffff));
            scene.start_backdrop(backdrop(device_bounds(0., 0., 130., 24.), 24., 1.));
            scene.end_backdrop();
            scene.end_backdrop_root();
        });
        let sigma = 24. - WEBKIT_BLUR_NARROWING;
        for x in 0..width {
            let (mut sum, mut total) = (0f32, 0f32);
            for source in 0..width {
                let weight = (-((source - x) as f32).powi(2) / (2. * sigma * sigma)).exp();
                sum += weight * if source >= 61 { 255. } else { 0. };
                total += weight;
            }
            let expected = (sum / total).round() as i32;
            for y in [0, 12, 23] {
                assert_near(
                    rgb_at(&image, x as u32, y),
                    [expected; 3],
                    3,
                    &format!("({x}, {y})"),
                );
            }
        }
    }

    #[test]
    fn backdrop_keeps_a_uniform_colour_up_to_its_edges() {
        let paint_below = |scene: &mut Scene| {
            scene.insert_primitive(solid_quad(device_bounds(0., 0., 48., 48.), 0x3772b6));
        };
        let plain = render(48, 48, paint_below);
        // Partly outside the target, which the blur doesn't sample, like the outside of the
        // element: what it does sample is weighed up, so the edges don't darken.
        let filtered = render(48, 48, |scene| {
            paint_below(scene);
            scene.start_backdrop(backdrop(device_bounds(-10., -10., 40., 40.), 6., 1.));
            scene.end_backdrop();
            scene.end_backdrop_root();
        });
        for (x, y, pixel) in filtered.enumerate_pixels() {
            let expected = plain.get_pixel(x, y).0;
            assert_near(
                [pixel[0] as i32, pixel[1] as i32, pixel[2] as i32],
                [expected[0] as i32, expected[1] as i32, expected[2] as i32],
                1,
                &format!("({x}, {y})"),
            );
        }
    }

    #[test]
    fn backdrop_saturates_as_css_saturate_does() {
        let image = render(16, 16, |scene| {
            scene.insert_primitive(solid_quad(device_bounds(0., 0., 16., 16.), 0x3772b6));
            scene.start_backdrop(backdrop(device_bounds(0., 0., 16., 16.), 0., 1.65));
            scene.end_backdrop();
            scene.end_backdrop_root();
        });
        // CSS's matrix on the colour values: (55, 114, 182) becomes (21.6, 119.0, 231.2), as
        // WebKit draws it.
        assert_near(rgb_at(&image, 8, 8), [22, 119, 231], 2, "saturated");
    }

    #[test]
    fn backdrop_is_clipped_to_its_rounded_bounds_and_leaves_the_rest_alone() {
        let element = device_bounds(16., 16., 32., 32.);
        let paint = |scene: &mut Scene, filtered: bool| {
            for stripe in 0..16 {
                let color = if stripe % 2 == 0 { 0x000000 } else { 0xffffff };
                let bounds = device_bounds(stripe as f32 * 4., 0., 4., 64.);
                scene.insert_primitive(solid_quad(bounds, color));
            }
            if filtered {
                let mut backdrop = backdrop(element, 3., 1.);
                backdrop.corner_radii = Corners::all(ScaledPixels(8.));
                scene.start_backdrop(backdrop);
                scene.end_backdrop();
                scene.end_backdrop_root();
            }
            // Painted later, over part of the element and beside it.
            scene.insert_primitive(solid_quad(device_bounds(40., 40., 20., 20.), 0x2060c0));
            let mut translucent = solid_quad(device_bounds(4., 20., 20., 8.), 0);
            translucent.background = gpui::Hsla::from(gpui::rgba(0xff000080)).into();
            scene.insert_primitive(translucent);
        };
        let plain = render(64, 64, |scene| paint(scene, false));
        let filtered = render(64, 64, |scene| paint(scene, true));

        let inside_rounded = |x: u32, y: u32| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let corner_x = x.clamp(24., 40.);
            let corner_y = y.clamp(24., 40.);
            (16. ..48.).contains(&x)
                && (16. ..48.).contains(&y)
                && (x - corner_x).hypot(y - corner_y) < 7.5
        };
        let mut changed = 0;
        for (x, y, pixel) in filtered.enumerate_pixels() {
            if inside_rounded(x, y) {
                changed += (pixel != plain.get_pixel(x, y)) as usize;
            } else if !(16..48).contains(&x) || !(16..48).contains(&y) {
                assert_eq!(
                    pixel,
                    plain.get_pixel(x, y),
                    "outside the element at ({x}, {y})"
                );
            } else {
                // The rounded corners, outside the radius, apart from their antialiased edge.
                let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                let distance = (cx - cx.clamp(24., 40.)).hypot(cy - cy.clamp(24., 40.));
                if distance > 8.5 {
                    assert_eq!(pixel, plain.get_pixel(x, y), "in a corner at ({x}, {y})");
                }
            }
        }
        assert!(changed > 500, "only {changed} pixels were filtered");
        // Stripes 4 pixels wide, blurred by 3: grey.
        assert_near(rgb_at(&filtered, 30, 30), [128; 3], 24, "blurred stripes");
        // The opaque quad painted later is drawn over the backdrop, unchanged.
        assert_eq!(filtered.get_pixel(44, 44), plain.get_pixel(44, 44));
    }

    #[test]
    fn backdrop_within_a_backdrop_root_sees_only_what_the_root_drew() {
        // The ⌘K palette's structure: a panel with a backdrop filter inside a scrim with one.
        let window = device_bounds(0., 0., 32., 32.);
        let panel = device_bounds(8., 8., 16., 16.);
        let paint = |scene: &mut Scene, nested: bool| {
            scene.insert_primitive(solid_quad(window, 0xffffff));
            scene.start_backdrop(backdrop(window, 4., 1.));
            scene.end_backdrop();
            let mut scrim = solid_quad(window, 0);
            scrim.background = gpui::black().opacity(0.3).into();
            scene.insert_primitive(scrim);
            if !nested {
                scene.end_backdrop_root();
            }
            scene.start_backdrop(backdrop(panel, 6., 1.65));
            scene.end_backdrop();
            let mut glass = solid_quad(panel, 0);
            glass.background = gpui::white().opacity(0.84).into();
            scene.insert_primitive(glass);
            scene.end_backdrop_root();
            if nested {
                scene.end_backdrop_root();
            }
        };
        let sibling = render(32, 32, |scene| paint(scene, false));
        let nested = render(32, 32, |scene| paint(scene, true));
        // Beside the scrim, the panel's backdrop is the darkened page: 84% white over 70%.
        assert_near(rgb_at(&sibling, 16, 16), [243; 3], 1, "sibling panel");
        // Within it, as in WebKit, it is only the scrim's own black, drawn over the darkened
        // page once more: 84% white over 49%.
        assert_near(rgb_at(&nested, 16, 16), [234; 3], 1, "nested panel");
        assert_eq!(
            nested.get_pixel(2, 2),
            sibling.get_pixel(2, 2),
            "outside the panel"
        );
    }
}
