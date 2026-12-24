// SPDX-License-Identifier: GPL-3.0-or-later

//! BC7 on the graphics card (feature `gpu`, ADR-0004 section 39).
//!
//! `block_compression` ships its encoder twice: as Rust for the CPU and as
//! WGSL compute shaders run through `wgpu`. Both are ports of the same Intel
//! ISPC kernels and give the same quality for the same preset (measured on
//! eight mod textures: equal PSNR to the decimal); the GPU is
//! about 20 times quicker than 16 CPU threads on an RTX 5080 and slower than
//! the CPU on a small integrated GPU. So the GPU is only opened over Vulkan
//! (no shader compiler to ship, the driver caches the compiled pipeline), and
//! [`calibrate`] times it against the CPU on a synthetic image before a build
//! uses it.
//!
//! Every failure is soft: no adapter, a software adapter, an error reported by
//! the device, a lost device or a timeout all make [`GpuBc7::encode`] return
//! an error, after which the caller encodes on the CPU for the rest of the
//! build. Nothing here panics into the caller, which may be the Godot DLL.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use block_compression::{BC7Settings, CompressionVariant, GpuBlockCompressor};
use wgpu::{
    Backends, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, ComputePassDescriptor,
    Device, DeviceDescriptor, DeviceType, ExperimentalFeatures, Extent3d, Features, Instance,
    InstanceDescriptor, InstanceFlags, Limits, MapMode, MemoryHints, Origin3d, PollType,
    PowerPreference, Queue, RequestAdapterOptions, TexelCopyBufferLayout, TexelCopyTextureInfo,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor, Trace,
};

/// Pixel rows per GPU submission. One submission of a 4096 px wide strip at
/// `fast` takes about 10 ms on an RTX 5080 and about 0.4 s on a two-unit
/// integrated GPU: far below the two-second Windows GPU watchdog either way.
/// Each strip is uploaded on its own, so memory stays small for any size.
const STRIP_ROWS: u32 = 256;

/// How long one strip may take before the GPU counts as stuck.
const STRIP_TIMEOUT: Duration = Duration::from_secs(20);

/// A Vulkan device with the BC7 pipeline built.
pub struct GpuBc7 {
    device: Device,
    queue: Queue,
    compressor: Mutex<GpuBlockCompressor>,
    /// Set by the device's error and lost callbacks; once set the GPU is not
    /// used again.
    failed: Arc<AtomicBool>,
    max_side: u32,
    name: String,
}

impl std::fmt::Debug for GpuBc7 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuBc7")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl GpuBc7 {
    /// Opens the best hardware Vulkan adapter and builds the BC7 pipeline;
    /// `Err` says why there is none. The first open on a machine compiles the
    /// shader (about 4 s); the driver keeps it, so later opens take
    /// milliseconds.
    ///
    /// # Errors
    ///
    /// A sentence for the build log.
    pub fn open() -> Result<Self, String> {
        catch_unwind(AssertUnwindSafe(Self::open_inner))
            .unwrap_or_else(|_| Err("the GPU set-up panicked".to_owned()))
    }

    fn open_inner() -> Result<Self, String> {
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::VULKAN,
            flags: InstanceFlags::empty(),
            memory_budget_thresholds: Default::default(),
            backend_options: Default::default(),
            display: None,
        });
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            // `COTOROID_GPU_POWER=low` asks for the low-power adapter (an
            // integrated GPU beside a discrete one), to check the choice there.
            power_preference: if std::env::var("COTOROID_GPU_POWER").as_deref() == Ok("low") {
                PowerPreference::LowPower
            } else {
                PowerPreference::HighPerformance
            },
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no Vulkan adapter ({e})"))?;
        let info = adapter.get_info();
        if info.device_type == DeviceType::Cpu {
            return Err(format!("{} is a software adapter", info.name));
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("cotoroid bc7"),
            required_features: Features::empty(),
            required_limits: Limits::default(),
            experimental_features: ExperimentalFeatures::disabled(),
            memory_hints: MemoryHints::Performance,
            trace: Trace::Off,
        }))
        .map_err(|e| format!("{}: no device ({e})", info.name))?;
        let failed = Arc::new(AtomicBool::new(false));
        let on_error = Arc::clone(&failed);
        device.on_uncaptured_error(Arc::new(move |_| on_error.store(true, Ordering::SeqCst)));
        let on_lost = Arc::clone(&failed);
        device.set_device_lost_callback(move |_, _| on_lost.store(true, Ordering::SeqCst));
        let compressor = GpuBlockCompressor::new(device.clone(), queue.clone());
        let _ = device.poll(PollType::Wait {
            submission_index: None,
            timeout: Some(STRIP_TIMEOUT),
        });
        if failed.load(Ordering::SeqCst) {
            return Err(format!("{}: the BC7 shader did not build", info.name));
        }
        Ok(Self {
            max_side: device.limits().max_texture_dimension_2d,
            device,
            queue,
            compressor: Mutex::new(compressor),
            failed,
            name: format!("{} (Vulkan)", info.name),
        })
    }

    /// The adapter's name, for the build log.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the device has reported an error or was lost.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::SeqCst)
    }

    /// Marks the GPU as unusable for the rest of its life.
    pub fn disable(&self) {
        self.failed.store(true, Ordering::SeqCst);
    }

    /// Encodes `pixels` (RGBA8, `width` x `height`, both multiples of four,
    /// top row first) as BC7 with `settings`. Calls from several threads take
    /// turns.
    ///
    /// # Errors
    ///
    /// When the GPU has failed before, the level is wider than the device
    /// allows, or the device reports an error, is lost or times out.
    pub fn encode(
        &self,
        settings: BC7Settings,
        pixels: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        if self.failed() {
            return Err("the GPU failed earlier".to_owned());
        }
        if width > self.max_side || !width.is_multiple_of(4) || !height.is_multiple_of(4) {
            return Err(format!("{width}x{height} does not fit the GPU path"));
        }
        let mut compressor = self
            .compressor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let out = catch_unwind(AssertUnwindSafe(|| {
            self.encode_locked(&mut compressor, settings, pixels, width, height)
        }))
        .unwrap_or_else(|_| Err("the GPU encode panicked".to_owned()));
        if out.is_err() || self.failed() {
            self.disable();
            return Err(out
                .err()
                .unwrap_or_else(|| "the GPU reported an error".to_owned()));
        }
        out
    }

    fn encode_locked(
        &self,
        compressor: &mut GpuBlockCompressor,
        settings: BC7Settings,
        pixels: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        let variant = CompressionVariant::BC7(settings);
        let total = variant.blocks_byte_size(width, height) as u64;
        let staging = self.device.create_buffer(&BufferDescriptor {
            label: Some("bc7 staging"),
            size: total,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let row_bytes = width as usize * 4;
        let mut y = 0;
        while y < height {
            let rows = STRIP_ROWS.min(height - y);
            let texture = self.device.create_texture(&TextureDescriptor {
                label: Some("bc7 strip"),
                size: Extent3d {
                    width,
                    height: rows,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let src = &pixels[y as usize * row_bytes..(y + rows) as usize * row_bytes];
            self.queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: Origin3d::ZERO,
                    aspect: TextureAspect::All,
                },
                src,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(rows),
                },
                Extent3d {
                    width,
                    height: rows,
                    depth_or_array_layers: 1,
                },
            );
            let strip_bytes = variant.blocks_byte_size(width, rows) as u64;
            let blocks = self.device.create_buffer(&BufferDescriptor {
                label: Some("bc7 blocks"),
                size: strip_bytes,
                usage: BufferUsages::COPY_SRC | BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            let view = texture.create_view(&TextureViewDescriptor::default());
            compressor.add_compression_task(variant, &view, width, rows, &blocks, None, None);
            let mut encoder = self
                .device
                .create_command_encoder(&CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor::default());
                compressor.compress(&mut pass);
            }
            let offset = variant.blocks_byte_size(width, y) as u64;
            encoder.copy_buffer_to_buffer(&blocks, 0, &staging, offset, strip_bytes);
            let index = self.queue.submit([encoder.finish()]);
            self.device
                .poll(PollType::Wait {
                    submission_index: Some(index),
                    timeout: Some(STRIP_TIMEOUT),
                })
                .map_err(|e| format!("GPU wait: {e}"))?;
            if self.failed() {
                return Err("the GPU reported an error".to_owned());
            }
            y += rows;
        }
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(STRIP_TIMEOUT),
            })
            .map_err(|e| format!("GPU read-back wait: {e}"))?;
        rx.recv_timeout(STRIP_TIMEOUT)
            .map_err(|_| "GPU read-back never finished".to_owned())?
            .map_err(|e| format!("GPU read-back: {e}"))?;
        let out = slice
            .get_mapped_range()
            .map_err(|e| format!("GPU read-back range: {e}"))?
            .to_vec();
        staging.unmap();
        Ok(out)
    }
}

/// Side of the synthetic calibration image. 1024 px was too small: there the
/// fixed cost of a GPU round trip hid most of the difference (RTX 5080: GPU
/// `fast` 8 ms against CPU `ultra_fast` 7 ms; at 2048 px 54 ms against 112 ms;
/// at 4096 px 0.17 s against 0.44 s).
pub const CALIBRATION_SIDE: u32 = 2048;

/// A 2048 x 2048 RGBA image with alpha that looks enough like a texture to
/// time the encoders on: smooth gradients, a fine pattern, hard edges and
/// noise. The same bytes every time.
#[must_use]
pub fn calibration_image() -> Vec<u8> {
    let side = CALIBRATION_SIDE;
    let mut seed = 0x51ed_270b_u32;
    let mut out = Vec::with_capacity(side as usize * side as usize * 4);
    for y in 0..side {
        for x in 0..side {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = seed & 0x1f;
            let checker = if (x / 64 + y / 64) % 2 == 0 { 40 } else { 0 };
            let stripe = ((x ^ y) & 0x0f) * 3;
            let r = (x * 255 / side + noise + checker).min(255);
            let g = (y * 255 / side + stripe).min(255);
            let b = ((x + y) * 255 / (2 * side) + noise / 2 + checker).min(255);
            let a = if (x / 256 + y / 256) % 3 == 0 {
                (x * 255 / side).min(255)
            } else {
                255
            };
            out.extend([r as u8, g as u8, b as u8, a as u8]);
        }
    }
    out
}

// The figure only steers the encoder choice and is printed in the build log;
// the cache bytes already depend on that choice and on this machine's timings,
// so the reproducibility ban on platform float functions (ADR-0006) does not
// reach it.
#[allow(clippy::disallowed_methods)]
fn psnr_rgba(a: &[u8], b: &[u8]) -> f64 {
    let mut se = 0_f64;
    let mut n = 0_f64;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for c in 0..4 {
            let d = f64::from(pa[c]) - f64::from(pb[c]);
            se += d * d;
            n += 1.0;
        }
    }
    if se == 0.0 {
        99.0
    } else {
        10.0 * (255.0_f64 * 255.0 / (se / n)).log10()
    }
}

/// What [`select_encoder`] found, for the build log.
#[derive(Debug, Clone)]
pub struct Selection {
    /// The encoder to build with.
    pub encoder: crate::bc::BlockEncoder,
    /// One line: the adapter, the timings and the choice, or why the CPU.
    pub report: String,
}

/// Opens the GPU, times it against the CPU on [`calibration_image`] and
/// returns the encoder [`crate::bc::choose_encoder`] picks. Takes a few
/// hundred milliseconds, plus about 4 s the first time a machine compiles the
/// shader. Never fails: the CPU is the answer when anything goes wrong.
#[must_use]
// The calibration times the encoders on this machine to choose one. The
// choice only decides speed and the large-level preset, which is part of the
// texture-store key; the simulation never sees it.
#[allow(clippy::disallowed_methods)]
pub fn select_encoder() -> Selection {
    use crate::bc::{BlockEncoder, Calibration, EncoderChoice, choose_encoder, encode_padded_cpu};
    use std::time::Instant;
    let gpu = match GpuBc7::open() {
        Ok(g) => Arc::new(g),
        Err(why) => {
            return Selection {
                encoder: BlockEncoder::default(),
                report: format!("BC7 on the CPU: {why}"),
            };
        }
    };
    let side = CALIBRATION_SIDE;
    let image = calibration_image();
    let ultra = BC7Settings::alpha_ultrafast();
    let fast = BC7Settings::alpha_fast();
    let t = Instant::now();
    let cpu_blocks = encode_padded_cpu(CompressionVariant::BC7(ultra), &image, side, side);
    let cpu_ultra_fast = t.elapsed().as_secs_f64();
    // The best of two runs, since the first can still carry driver warm-up;
    // one run when it is already slower than `limit`.
    let timed = |settings: BC7Settings, limit: f64| {
        let mut best = f64::INFINITY;
        let mut out = Err(String::new());
        for _ in 0..2 {
            let t = Instant::now();
            out = gpu.encode(settings, &image, side, side);
            best = best.min(t.elapsed().as_secs_f64());
            if out.is_err() || best > limit {
                break;
            }
        }
        (best, out)
    };
    // The first dispatch carries driver start-up; it is not timed.
    let warm = gpu.encode(ultra, &image[..side as usize * 4 * 64], side, 64);
    let (gpu_ultra_fast, ultra_blocks) = timed(ultra, cpu_ultra_fast);
    // `fast` costs about ten times `ultra_fast`; a GPU that is not four
    // times quicker at `ultra_fast` cannot win at `fast` (an integrated GPU
    // spent 2.8 s on it), so it is not timed.
    let (gpu_fast, fast_ok) = if gpu_ultra_fast * 4.0 <= cpu_ultra_fast {
        let (t, r) = timed(fast, cpu_ultra_fast);
        (t, r.map(|_| ()))
    } else {
        (f64::INFINITY, Ok(()))
    };
    let ultra_blocks = match (warm, ultra_blocks, fast_ok) {
        (Ok(_), Ok(u), Ok(())) => u,
        (w, u, f) => {
            let why = [w.err(), u.err(), f.err()].into_iter().flatten().next();
            return Selection {
                encoder: BlockEncoder::default(),
                report: format!(
                    "BC7 on the CPU: {} failed the test encode ({})",
                    gpu.name(),
                    why.unwrap_or_default()
                ),
            };
        }
    };
    let decode = |blocks: &[u8]| {
        let mut px = vec![0_u8; image.len()];
        block_compression::decode::decompress_blocks_as_rgba8(
            CompressionVariant::BC7(ultra),
            side,
            side,
            blocks,
            &mut px,
        );
        px
    };
    // Same preset on both: the GPU must decode as close to the source as
    // the CPU does (they measured equal to the decimal on real textures).
    let gpu_psnr = psnr_rgba(&image, &decode(&ultra_blocks));
    let cpu_psnr = psnr_rgba(&image, &decode(&cpu_blocks));
    let calibration = Calibration {
        cpu_ultra_fast,
        gpu_fast,
        gpu_ultra_fast,
        gpu_output_ok: gpu_psnr + 0.5 >= cpu_psnr,
    };
    let gpu_fast_text = if gpu_fast.is_finite() {
        format!("{:.0} ms", gpu_fast * 1000.0)
    } else {
        "not timed".to_owned()
    };
    let figures = format!(
        "test {side} px: CPU ultra_fast {:.0} ms, GPU ultra_fast {:.0} ms, GPU fast {gpu_fast_text}; \
         ultra_fast PSNR GPU {gpu_psnr:.1} dB, CPU {cpu_psnr:.1} dB",
        cpu_ultra_fast * 1000.0,
        gpu_ultra_fast * 1000.0,
    );
    match choose_encoder(&calibration) {
        EncoderChoice::Gpu(large) => Selection {
            report: format!(
                "BC7 on the GPU, {}, large levels {} ({figures})",
                gpu.name(),
                large.name()
            ),
            encoder: BlockEncoder::with_gpu(gpu, large),
        },
        EncoderChoice::Cpu => Selection {
            encoder: BlockEncoder::default(),
            report: format!(
                "BC7 on the CPU: {} is not quicker or its output looked wrong ({figures})",
                gpu.name()
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bc::{Bc7Large, BlockEncoder, Encoder, decode_level, encode_padded_cpu};

    /// The GPU of this machine, or `None` (the test then checks nothing more:
    /// CI machines and many test hosts have no Vulkan adapter).
    fn gpu() -> Option<Arc<GpuBc7>> {
        match GpuBc7::open() {
            Ok(g) => Some(Arc::new(g)),
            Err(why) => {
                eprintln!("no GPU for this test: {why}");
                None
            }
        }
    }

    /// The top-left `w` x `h` of the calibration image.
    fn crop(w: u32, h: u32) -> Vec<u8> {
        let full = calibration_image();
        let stride = CALIBRATION_SIDE as usize * 4;
        (0..h as usize)
            .flat_map(|y| full[y * stride..y * stride + w as usize * 4].to_vec())
            .collect()
    }

    fn psnr_of(blocks: &[u8], image: &[u8], side: u32) -> f64 {
        psnr_rgba(
            image,
            &decode_level(Encoder::Bc7 { alpha: true }, blocks, side, side),
        )
    }

    #[test]
    fn the_calibration_image_is_stable_and_has_alpha() {
        let a = calibration_image();
        assert_eq!(a.len(), (CALIBRATION_SIDE * CALIBRATION_SIDE * 4) as usize);
        assert_eq!(a, calibration_image());
        assert!(a.as_chunks::<4>().0.iter().any(|p| p[3] < 255));
        assert!(a.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    }

    #[test]
    fn a_gpu_encode_matches_the_cpu_quality_at_the_same_preset() {
        let Some(gpu) = gpu() else { return };
        // 1024 x 600: four strips of 256 rows and a short one of 88.
        let (w, h) = (1024_u32, 600_u32);
        let image = crop(w, h);
        let settings = BC7Settings::alpha_fast();
        let gpu_blocks = gpu.encode(settings, &image, w, h).unwrap();
        let cpu_blocks = encode_padded_cpu(CompressionVariant::BC7(settings), &image, w, h);
        assert_eq!(gpu_blocks.len(), cpu_blocks.len());
        let decode = |b: &[u8]| decode_level(Encoder::Bc7 { alpha: true }, b, w, h);
        let (g, c) = (
            psnr_rgba(&image, &decode(&gpu_blocks)),
            psnr_rgba(&image, &decode(&cpu_blocks)),
        );
        assert!((g - c).abs() < 0.5, "GPU {g:.2} dB, CPU {c:.2} dB");
        assert!(!gpu.failed());
    }

    #[test]
    fn a_failed_gpu_hands_the_level_to_the_cpu_with_the_same_preset() {
        let Some(gpu) = gpu() else { return };
        let side = 512;
        let image = crop(side, side);
        let encoder = BlockEncoder::with_gpu(Arc::clone(&gpu), Bc7Large::Fast);
        let on_gpu = encoder.encode_level(Encoder::Bc7 { alpha: true }, &image, side, side);
        assert!(!encoder.gpu_failed());
        gpu.disable();
        assert!(encoder.gpu_failed());
        let after = encoder.encode_level(Encoder::Bc7 { alpha: true }, &image, side, side);
        let cpu = BlockEncoder::cpu(Bc7Large::Fast).encode_level(
            Encoder::Bc7 { alpha: true },
            &image,
            side,
            side,
        );
        assert_eq!(after, cpu, "the CPU finishes with the same preset");
        assert!((psnr_of(&on_gpu, &image, side) - psnr_of(&cpu, &image, side)).abs() < 0.5);
        assert!(
            gpu.encode(BC7Settings::alpha_fast(), &image, side, side)
                .is_err()
        );
    }

    #[test]
    fn selection_always_answers_and_says_why() {
        let s = select_encoder();
        assert!(s.report.starts_with("BC7 on the"), "{}", s.report);
        assert_eq!(s.encoder.has_gpu(), s.report.starts_with("BC7 on the GPU"));
        eprintln!("{}", s.report);
    }
}
