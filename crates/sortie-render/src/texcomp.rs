//! CPU encoders for block-compressed colour textures with a pre-built mip
//! chain: BC3 (S3TC DXT5) for desktop GL and ETC2 RGBA8 with EAC alpha for
//! GLES. Written from the format specifications (EXT_texture_compression_s3tc,
//! OES_compressed_ETC1_RGB8_texture and the GLES 3.0 ETC2/EAC appendix).
//!
//! The colour encoders aim for "good and fast", not archival quality: the
//! terrain macro colour is low-frequency satellite-style albedo where the
//! difference is invisible at flight distances. The ETC2 encoder only emits
//! the ETC1-compatible individual and differential modes, which every ETC2
//! decoder reads.

use std::thread;

use sortie_gl::CompressedFormat;

/// Builds the full mip chain of an sRGB `width` x `height` RGBA8 image and
/// encodes every level in `format`. Colour is averaged in linear light,
/// alpha linearly, matching what `glGenerateMipmap` does for sRGB textures.
pub fn compress_srgba_mips(
    rgba: &[u8],
    width: u32,
    height: u32,
    format: CompressedFormat,
) -> Vec<Vec<u8>> {
    debug_assert_eq!(rgba.len(), width as usize * height as usize * 4);
    let mut levels = Vec::new();
    let mut level = rgba.to_vec();
    let (mut w, mut h) = (width, height);
    loop {
        levels.push(encode_level(&level, w, h, format));
        if w == 1 && h == 1 {
            break;
        }
        let (next, nw, nh) = downsample_srgb(&level, w, h);
        level = next;
        w = nw;
        h = nh;
    }
    levels
}

/// Encodes one level; block rows are spread over the available cores.
fn encode_level(rgba: &[u8], width: u32, height: u32, format: CompressedFormat) -> Vec<u8> {
    let bw = width.div_ceil(4) as usize;
    let bh = height.div_ceil(4) as usize;
    let size = format.block_bytes();
    let row_bytes = bw * size;
    let mut out = vec![0u8; bh * row_bytes];
    let threads = thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(bh);
    let rows_per = bh.div_ceil(threads.max(1));
    thread::scope(|s| {
        for (chunk_i, chunk) in out.chunks_mut(rows_per * row_bytes).enumerate() {
            s.spawn(move || {
                for (r, row) in chunk.chunks_mut(row_bytes).enumerate() {
                    let by = chunk_i * rows_per + r;
                    for bx in 0..bw {
                        let block = read_block(rgba, width, height, bx, by);
                        let dst = &mut row[bx * size..(bx + 1) * size];
                        match format {
                            CompressedFormat::Bc3Srgb => {
                                dst.copy_from_slice(&encode_bc3(&block));
                            }
                            CompressedFormat::Etc2Srgba8 => {
                                dst.copy_from_slice(&encode_etc2_eac(&block));
                            }
                            CompressedFormat::Bc1Srgb => {
                                dst.copy_from_slice(&bc1_of(&encode_bc3(&block)));
                            }
                        }
                    }
                }
            });
        }
    });
    out
}

/// The colour half of a BC3 block on its own. BC1 has four colours only while
/// the first end is the larger number, which BC3 does not ask for.
fn bc1_of(bc3: &[u8; 16]) -> [u8; 8] {
    let mut b = [0u8; 8];
    b.copy_from_slice(&bc3[8..]);
    let ends = (
        u16::from_le_bytes([b[0], b[1]]),
        u16::from_le_bytes([b[2], b[3]]),
    );
    if ends.0 < ends.1 {
        b = [b[2], b[3], b[0], b[1], b[4], b[5], b[6], b[7]];
        for i in &mut b[4..] {
            // 0 and 1 change places, and so do 2 and 3.
            *i ^= 0x55;
        }
    } else if ends.0 == ends.1 {
        b[4..].fill(0);
    }
    b
}

/// The 16 texels of block (bx, by) in row-major order; texels past the
/// image edge repeat the last row or column.
fn read_block(rgba: &[u8], width: u32, height: u32, bx: usize, by: usize) -> [[u8; 4]; 16] {
    let mut block = [[0u8; 4]; 16];
    for (i, texel) in block.iter_mut().enumerate() {
        let x = (bx * 4 + i % 4).min(width as usize - 1);
        let y = (by * 4 + i / 4).min(height as usize - 1);
        let o = (y * width as usize + x) * 4;
        texel.copy_from_slice(&rgba[o..o + 4]);
    }
    block
}

fn srgb_to_linear(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

/// Halves an sRGB RGBA8 image with a 2x2 box filter (colour in linear
/// light). Odd edges repeat the last texel.
fn downsample_srgb(rgba: &[u8], width: u32, height: u32) -> (Vec<u8>, u32, u32) {
    let lut: Vec<f32> = (0..=255u8).map(srgb_to_linear).collect();
    let (nw, nh) = ((width / 2).max(1), (height / 2).max(1));
    let mut out = vec![0u8; nw as usize * nh as usize * 4];
    let at = |x: u32, y: u32| ((y.min(height - 1) * width + x.min(width - 1)) * 4) as usize;
    for y in 0..nh {
        for x in 0..nw {
            let taps = [
                at(2 * x, 2 * y),
                at(2 * x + 1, 2 * y),
                at(2 * x, 2 * y + 1),
                at(2 * x + 1, 2 * y + 1),
            ];
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..3 {
                let sum: f32 = taps.iter().map(|&t| lut[rgba[t + c] as usize]).sum();
                out[o + c] = linear_to_srgb(sum * 0.25);
            }
            let a: u32 = taps.iter().map(|&t| u32::from(rgba[t + 3])).sum();
            out[o + 3] = ((a + 2) / 4) as u8;
        }
    }
    (out, nw, nh)
}

// ---------------------------------------------------------------- BC3 ----

/// One BC3 block: 8 bytes of alpha, then a 4-colour BC1 block.
fn encode_bc3(block: &[[u8; 4]; 16]) -> [u8; 16] {
    let mut alpha = [0u8; 16];
    let mut rgb = [[0f32; 3]; 16];
    for (i, t) in block.iter().enumerate() {
        alpha[i] = t[3];
        rgb[i] = [f32::from(t[0]), f32::from(t[1]), f32::from(t[2])];
    }
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&encode_bc3_alpha(&alpha));
    out[8..].copy_from_slice(&encode_bc1_color(&rgb));
    out
}

fn bc3_alpha_palette(a0: u8, a1: u8) -> [i32; 8] {
    let (a, b) = (i32::from(a0), i32::from(a1));
    let mut p = [a, b, 0, 0, 0, 0, 0, 0];
    if a0 > a1 {
        for k in 1..7 {
            p[k + 1] = ((7 - k as i32) * a + k as i32 * b) / 7;
        }
    } else {
        for k in 1..5 {
            p[k + 1] = ((5 - k as i32) * a + k as i32 * b) / 5;
        }
        p[7] = 255;
    }
    p
}

/// Best indices into `palette` and the summed squared error.
fn nearest_indices(values: &[u8; 16], palette: &[i32; 8]) -> ([u8; 16], i64) {
    let mut idx = [0u8; 16];
    let mut err = 0i64;
    for (i, &v) in values.iter().enumerate() {
        let (best, e) = palette
            .iter()
            .enumerate()
            .map(|(k, &p)| (k, (i32::from(v) - p).pow(2)))
            .min_by_key(|&(_, e)| e)
            .unwrap_or((0, 0));
        idx[i] = best as u8;
        err += i64::from(e);
    }
    (idx, err)
}

/// Tries the 8-level mode on the full range and the 6-level mode (which has
/// exact 0 and 255) on the range of the other values; keeps the better.
fn encode_bc3_alpha(alpha: &[u8; 16]) -> [u8; 8] {
    let lo = *alpha.iter().min().unwrap_or(&0);
    let hi = *alpha.iter().max().unwrap_or(&0);
    let mut best = (hi, lo, [0u8; 16], i64::MAX);
    if hi > lo {
        let (idx, err) = nearest_indices(alpha, &bc3_alpha_palette(hi, lo));
        best = (hi, lo, idx, err);
    }
    let inner = alpha.iter().copied().filter(|&a| a != 0 && a != 255);
    let (ilo, ihi) = inner.fold((255u8, 0u8), |(l, h), a| (l.min(a), h.max(a)));
    let (a0, a1) = if ilo <= ihi { (ilo, ihi) } else { (lo, lo) };
    let (idx, err) = nearest_indices(alpha, &bc3_alpha_palette(a0.min(a1), a0.max(a1)));
    if err < best.3 {
        best = (a0.min(a1), a0.max(a1), idx, err);
    }
    let mut bits = 0u64;
    for (i, &k) in best.2.iter().enumerate() {
        bits |= u64::from(k) << (3 * i);
    }
    let mut out = [0u8; 8];
    out[0] = best.0;
    out[1] = best.1;
    out[2..].copy_from_slice(&bits.to_le_bytes()[..6]);
    out
}

fn to565(c: [f32; 3]) -> u16 {
    let r = (c[0].clamp(0.0, 255.0) * 31.0 / 255.0).round() as u16;
    let g = (c[1].clamp(0.0, 255.0) * 63.0 / 255.0).round() as u16;
    let b = (c[2].clamp(0.0, 255.0) * 31.0 / 255.0).round() as u16;
    (r << 11) | (g << 5) | b
}

fn from565(c: u16) -> [f32; 3] {
    let r = (c >> 11) & 31;
    let g = (c >> 5) & 63;
    let b = c & 31;
    [
        f32::from((r << 3) | (r >> 2)),
        f32::from((g << 2) | (g >> 4)),
        f32::from((b << 3) | (b >> 2)),
    ]
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Indices and error of `px` against the 4-colour palette of (c0, c1).
fn bc1_fit(px: &[[f32; 3]; 16], c0: u16, c1: u16) -> ([u8; 16], f32) {
    let (e0, e1) = (from565(c0), from565(c1));
    let pal = [e0, e1, mix3(e0, e1, 1.0 / 3.0), mix3(e0, e1, 2.0 / 3.0)];
    let mut idx = [0u8; 16];
    let mut err = 0.0;
    for (i, p) in px.iter().enumerate() {
        let (k, e) = pal
            .iter()
            .enumerate()
            .map(|(k, c)| (k, dist2(*p, *c)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, 0.0));
        idx[i] = k as u8;
        err += e;
    }
    (idx, err)
}

/// Endpoints on the principal axis, then two least-squares refinements.
fn encode_bc1_color(px: &[[f32; 3]; 16]) -> [u8; 8] {
    let mut mean = [0f32; 3];
    for p in px {
        for c in 0..3 {
            mean[c] += p[c] / 16.0;
        }
    }
    let mut cov = [[0f32; 3]; 3];
    for p in px {
        let d = [p[0] - mean[0], p[1] - mean[1], p[2] - mean[2]];
        for r in 0..3 {
            for c in 0..3 {
                cov[r][c] += d[r] * d[c];
            }
        }
    }
    let mut axis = [1.0f32, 1.0, 1.0];
    for _ in 0..8 {
        let n = [
            cov[0][0] * axis[0] + cov[0][1] * axis[1] + cov[0][2] * axis[2],
            cov[1][0] * axis[0] + cov[1][1] * axis[1] + cov[1][2] * axis[2],
            cov[2][0] * axis[0] + cov[2][1] * axis[1] + cov[2][2] * axis[2],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len < 1e-6 {
            break;
        }
        axis = [n[0] / len, n[1] / len, n[2] / len];
    }
    let (mut tmin, mut tmax) = (f32::MAX, f32::MIN);
    for p in px {
        let t =
            (p[0] - mean[0]) * axis[0] + (p[1] - mean[1]) * axis[1] + (p[2] - mean[2]) * axis[2];
        tmin = tmin.min(t);
        tmax = tmax.max(t);
    }
    let along = |t: f32| {
        [
            mean[0] + axis[0] * t,
            mean[1] + axis[1] * t,
            mean[2] + axis[2] * t,
        ]
    };
    let mut c0 = to565(along(tmax));
    let mut c1 = to565(along(tmin));
    let (mut idx, mut err) = bc1_fit(px, c0, c1);
    for _ in 0..2 {
        // Weight of endpoint 0 for each palette entry.
        const W: [f32; 4] = [1.0, 0.0, 2.0 / 3.0, 1.0 / 3.0];
        let (mut aa, mut ab, mut bb) = (0f32, 0f32, 0f32);
        let mut ax = [0f32; 3];
        let mut bx = [0f32; 3];
        for (i, p) in px.iter().enumerate() {
            let a = W[idx[i] as usize];
            let b = 1.0 - a;
            aa += a * a;
            ab += a * b;
            bb += b * b;
            for c in 0..3 {
                ax[c] += a * p[c];
                bx[c] += b * p[c];
            }
        }
        let det = aa * bb - ab * ab;
        if det.abs() < 1e-6 {
            break;
        }
        let mut e0 = [0f32; 3];
        let mut e1 = [0f32; 3];
        for c in 0..3 {
            e0[c] = (bb * ax[c] - ab * bx[c]) / det;
            e1[c] = (aa * bx[c] - ab * ax[c]) / det;
        }
        let (n0, n1) = (to565(e0), to565(e1));
        let (nidx, nerr) = bc1_fit(px, n0, n1);
        if nerr >= err {
            break;
        }
        (c0, c1, idx, err) = (n0, n1, nidx, nerr);
    }
    // c0 > c1 selects the 4-colour palette on every decoder.
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
        for k in &mut idx {
            *k = [1, 0, 3, 2][*k as usize];
        }
    } else if c0 == c1 {
        idx = [0; 16];
    }
    let mut bits = 0u32;
    for (i, &k) in idx.iter().enumerate() {
        bits |= u32::from(k) << (2 * i);
    }
    let mut out = [0u8; 8];
    out[..2].copy_from_slice(&c0.to_le_bytes());
    out[2..4].copy_from_slice(&c1.to_le_bytes());
    out[4..].copy_from_slice(&bits.to_le_bytes());
    out
}

// ----------------------------------------------------------- ETC2/EAC ----

/// ETC1 intensity modifier pairs (small, large) per table codeword.
const ETC_TABLES: [[i32; 2]; 8] = [
    [2, 8],
    [5, 17],
    [9, 29],
    [13, 42],
    [18, 60],
    [24, 80],
    [33, 106],
    [47, 183],
];

/// Modifier for pixel index value (msb, lsb) = 0..3: +a, +b, -a, -b.
fn etc_modifier(table: usize, index: usize) -> i32 {
    let [a, b] = ETC_TABLES[table];
    [a, b, -a, -b][index]
}

/// EAC alpha modifier tables.
const EAC_TABLES: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14],
    [-3, -7, -10, -13, 2, 6, 9, 12],
    [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12],
    [-3, -6, -8, -12, 2, 5, 7, 11],
    [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10],
    [-3, -5, -8, -11, 2, 4, 7, 10],
    [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9],
    [-2, -4, -8, -10, 1, 3, 7, 9],
    [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9],
    [-1, -2, -3, -10, 0, 1, 2, 9],
    [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

/// One ETC2 RGBA8 block: 8 bytes of EAC alpha, then 8 bytes of colour.
fn encode_etc2_eac(block: &[[u8; 4]; 16]) -> [u8; 16] {
    // ETC orders pixels column-major: j = x * 4 + y.
    let mut rgb = [[0i32; 3]; 16];
    let mut alpha = [0u8; 16];
    for (i, t) in block.iter().enumerate() {
        let j = (i % 4) * 4 + i / 4;
        rgb[j] = [i32::from(t[0]), i32::from(t[1]), i32::from(t[2])];
        alpha[j] = t[3];
    }
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&encode_eac_alpha(&alpha));
    out[8..].copy_from_slice(&encode_etc1_color(&rgb));
    out
}

fn encode_eac_alpha(alpha: &[u8; 16]) -> [u8; 8] {
    let lo = i32::from(*alpha.iter().min().unwrap_or(&0));
    let hi = i32::from(*alpha.iter().max().unwrap_or(&0));
    // (base, mult, table, indices, error)
    let mut best = (lo, 1i32, 13usize, [4u8; 16], i64::MAX);
    if lo == hi {
        // Table 13 has an exact 0 modifier at index 4.
        best.4 = 0;
    }
    for (t, tbl) in EAC_TABLES.iter().enumerate() {
        if best.4 == 0 {
            break;
        }
        let span = tbl[7] - tbl[3];
        let m0 = ((hi - lo) as f32 / span as f32).round() as i32;
        for mult in (m0 - 1).max(1)..=(m0 + 1).clamp(1, 15) {
            let centre = (lo + hi) as f32 * 0.5 - (tbl[7] + tbl[3]) as f32 * 0.5 * mult as f32;
            let b0 = centre.round() as i32;
            for base in (b0 - 1).max(0)..=(b0 + 1).min(255) {
                let mut idx = [0u8; 16];
                let mut err = 0i64;
                for (j, &a) in alpha.iter().enumerate() {
                    let (k, e) = tbl
                        .iter()
                        .enumerate()
                        .map(|(k, m)| (k, ((base + m * mult).clamp(0, 255) - i32::from(a)).pow(2)))
                        .min_by_key(|&(_, e)| e)
                        .unwrap_or((0, 0));
                    idx[j] = k as u8;
                    err += i64::from(e);
                    if err >= best.4 {
                        break;
                    }
                }
                if err < best.4 {
                    best = (base, mult, t, idx, err);
                }
            }
        }
    }
    let mut bits = 0u64;
    for (j, &k) in best.3.iter().enumerate() {
        bits |= u64::from(k) << (45 - 3 * j);
    }
    let mut out = [0u8; 8];
    out[0] = best.0 as u8;
    out[1] = ((best.1 as u8) << 4) | best.2 as u8;
    out[2..].copy_from_slice(&bits.to_be_bytes()[2..]);
    out
}

/// Best table and indices for one sub-block around `base`.
fn etc_fit_sub(rgb: &[[i32; 3]; 16], pixels: &[usize], base: [i32; 3]) -> (usize, [u8; 16], i64) {
    // The modifier is grey, so without clamping the best one is the one
    // nearest the pixel's mean offset from the base; clamping near black
    // and white rarely changes that choice, and the error below is exact.
    let mut offset3 = [0i32; 16];
    for &j in pixels {
        offset3[j] = (0..3).map(|c| rgb[j][c] - base[c]).sum();
    }
    let mut best = (0usize, [0u8; 16], i64::MAX);
    for t in 0..8 {
        let mut idx = [0u8; 16];
        let mut err = 0i64;
        for &j in pixels {
            let k = (0..4)
                .min_by_key(|&k| (3 * etc_modifier(t, k) - offset3[j]).abs())
                .unwrap_or(0);
            let m = etc_modifier(t, k);
            let e: i32 = (0..3)
                .map(|c| ((base[c] + m).clamp(0, 255) - rgb[j][c]).pow(2))
                .sum();
            idx[j] = k as u8;
            err += i64::from(e);
            if err >= best.2 {
                break;
            }
        }
        if err < best.2 {
            best = (t, idx, err);
        }
    }
    best
}

/// Candidate quantised bases around `avg` with `bits` per channel: every
/// combination of rounding each channel down or up. Rounding each channel
/// to nearest shifts the hue, and the grey modifiers cannot undo that.
fn etc_base_candidates(avg: [f32; 3], bits: u32) -> Vec<[i32; 3]> {
    let max = ((1 << bits) - 1) as f32;
    let lohi = avg.map(|v| {
        let q = v * max / 255.0;
        (
            q.floor().clamp(0.0, max) as i32,
            q.ceil().clamp(0.0, max) as i32,
        )
    });
    let mut out = Vec::with_capacity(8);
    for m in 0..8 {
        let c = [0, 1, 2].map(|i| {
            if m >> i & 1 == 0 {
                lohi[i].0
            } else {
                lohi[i].1
            }
        });
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// Best (quantised base, table, indices, error) for one sub-block.
fn etc_best_base(
    rgb: &[[i32; 3]; 16],
    pixels: &[usize],
    candidates: &[[i32; 3]],
    expand: impl Fn([i32; 3]) -> [i32; 3],
) -> ([i32; 3], usize, [u8; 16], i64) {
    let mut best = ([0; 3], 0, [0u8; 16], i64::MAX);
    for &q in candidates {
        let (t, idx, err) = etc_fit_sub(rgb, pixels, expand(q));
        if err < best.3 {
            best = (q, t, idx, err);
        }
    }
    best
}

fn encode_etc1_color(rgb: &[[i32; 3]; 16]) -> [u8; 8] {
    let ex5 = |q: [i32; 3]| q.map(|v| (v << 3) | (v >> 2));
    let ex4 = |q: [i32; 3]| q.map(|v| v * 17);
    let mut best: Option<(u64, i64)> = None;
    for flip in 0..2u64 {
        // flip 0: 2x4 left/right halves; flip 1: 4x2 top/bottom halves.
        let in_first = |j: usize| if flip == 0 { j / 4 < 2 } else { j % 4 < 2 };
        let subs: [Vec<usize>; 2] = [
            (0..16).filter(|&j| in_first(j)).collect(),
            (0..16).filter(|&j| !in_first(j)).collect(),
        ];
        let avg = |s: &[usize]| {
            let mut a = [0f32; 3];
            for &j in s {
                for c in 0..3 {
                    a[c] += rgb[j][c] as f32 / s.len() as f32;
                }
            }
            a
        };
        let (a0, a1) = (avg(&subs[0]), avg(&subs[1]));
        let mut try_word = |word: u64, err: i64| {
            if best.is_none_or(|(_, e)| err < e) {
                best = Some((word, err));
            }
        };
        let pack = |header: u64, t0: usize, t1: usize, i0: &[u8; 16], i1: &[u8; 16]| {
            let mut word = header | ((t0 as u64) << 37) | ((t1 as u64) << 34) | (flip << 32);
            for j in 0..16 {
                let k = if in_first(j) { i0[j] } else { i1[j] };
                word |= u64::from(k & 1) << j;
                word |= u64::from(k >> 1) << (j + 16);
            }
            word
        };

        // Differential: 5-bit first base, second within -4..=3 of it.
        let (q0, t0, i0, e0) = etc_best_base(rgb, &subs[0], &etc_base_candidates(a0, 5), ex5);
        let near: Vec<[i32; 3]> = etc_base_candidates(a1, 5)
            .into_iter()
            .filter(|q| (0..3).all(|c| (-4..=3).contains(&(q[c] - q0[c]))))
            .collect();
        if !near.is_empty() {
            let (q1, t1, i1, e1) = etc_best_base(rgb, &subs[1], &near, ex5);
            let mut h = 1u64 << 33;
            for c in 0..3 {
                let shift = 59 - 8 * c as u64;
                h |= (q0[c] as u64) << shift;
                h |= (((q1[c] - q0[c]) & 7) as u64) << (shift - 3);
            }
            try_word(pack(h, t0, t1, &i0, &i1), e0 + e1);
        }

        // Individual: two independent 4-bit bases. Only needed when the
        // halves are too far apart for the finer differential mode.
        if !near.is_empty() {
            continue;
        }
        let (r0, t0, i0, e0) = etc_best_base(rgb, &subs[0], &etc_base_candidates(a0, 4), ex4);
        let (r1, t1, i1, e1) = etc_best_base(rgb, &subs[1], &etc_base_candidates(a1, 4), ex4);
        let mut h = 0u64;
        for c in 0..3 {
            let shift = 60 - 8 * c as u64;
            h |= (r0[c] as u64) << shift;
            h |= (r1[c] as u64) << (shift - 4);
        }
        try_word(pack(h, t0, t1, &i0, &i1), e0 + e1);
    }
    best.map_or(0, |(w, _)| w).to_be_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference decoders straight from the format descriptions, used to
    /// check the encoders round-trip. (The GPU decode is checked by
    /// `examples/texcomp_check.rs`.)
    fn decode_bc3(b: &[u8; 16]) -> [[u8; 4]; 16] {
        let pal_a = bc3_alpha_palette(b[0], b[1]);
        let mut abits = [0u8; 8];
        abits[..6].copy_from_slice(&b[2..8]);
        let abits = u64::from_le_bytes(abits);
        let c0 = u16::from_le_bytes([b[8], b[9]]);
        let c1 = u16::from_le_bytes([b[10], b[11]]);
        let (e0, e1) = (from565(c0), from565(c1));
        let pal = [e0, e1, mix3(e0, e1, 1.0 / 3.0), mix3(e0, e1, 2.0 / 3.0)];
        let cbits = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
        let mut out = [[0u8; 4]; 16];
        for (i, t) in out.iter_mut().enumerate() {
            let c = pal[((cbits >> (2 * i)) & 3) as usize];
            *t = [
                c[0].round() as u8,
                c[1].round() as u8,
                c[2].round() as u8,
                pal_a[((abits >> (3 * i)) & 7) as usize] as u8,
            ];
        }
        out
    }

    fn decode_etc2_eac(b: &[u8; 16]) -> [[u8; 4]; 16] {
        let base = i32::from(b[0]);
        let mult = i32::from(b[1] >> 4);
        let tbl = EAC_TABLES[usize::from(b[1] & 15)];
        let mut ab = [0u8; 8];
        ab[2..].copy_from_slice(&b[2..8]);
        let ab = u64::from_be_bytes(ab);
        let w = u64::from_be_bytes(b[8..16].try_into().expect("8 bytes"));
        let diff = (w >> 33) & 1 == 1;
        let flip = (w >> 32) & 1 == 1;
        let (b0, b1) = if diff {
            let mut b0 = [0i32; 3];
            let mut b1 = [0i32; 3];
            for c in 0..3 {
                let shift = 59 - 8 * c as u64;
                let q = ((w >> shift) & 31) as i32;
                let raw = ((w >> (shift - 3)) & 7) as i32;
                let d = if raw >= 4 { raw - 8 } else { raw };
                let q1 = q + d;
                b0[c] = (q << 3) | (q >> 2);
                b1[c] = (q1 << 3) | (q1 >> 2);
            }
            (b0, b1)
        } else {
            let mut b0 = [0i32; 3];
            let mut b1 = [0i32; 3];
            for c in 0..3 {
                let shift = 60 - 8 * c as u64;
                b0[c] = ((w >> shift) & 15) as i32 * 17;
                b1[c] = ((w >> (shift - 4)) & 15) as i32 * 17;
            }
            (b0, b1)
        };
        let t0 = ((w >> 37) & 7) as usize;
        let t1 = ((w >> 34) & 7) as usize;
        let mut out = [[0u8; 4]; 16];
        for (i, t) in out.iter_mut().enumerate() {
            let (x, y) = (i % 4, i / 4);
            let j = x * 4 + y;
            let first = if flip { y < 2 } else { x < 2 };
            let (base_c, table) = if first { (b0, t0) } else { (b1, t1) };
            let k = (((w >> (j + 16)) & 1) << 1 | ((w >> j) & 1)) as usize;
            let m = etc_modifier(table, k);
            for c in 0..3 {
                t[c] = (base_c[c] + m).clamp(0, 255) as u8;
            }
            let ai = ((ab >> (45 - 3 * j)) & 7) as usize;
            t[3] = (base + tbl[ai] * mult).clamp(0, 255) as u8;
        }
        out
    }

    fn sample_block(seed: u32) -> [[u8; 4]; 16] {
        let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        let base = [next() % 200, next() % 200, next() % 200];
        let classes = [0u8, 64, 200, 240];
        let mut b = [[0u8; 4]; 16];
        for (i, t) in b.iter_mut().enumerate() {
            let g = (i % 4 + i / 4) as u32 * 6;
            for c in 0..3 {
                t[c] = (base[c] + g + next() % 8).min(255) as u8;
            }
            t[3] = classes[(next() % if seed.is_multiple_of(3) { 1 } else { 2 }) as usize
                + (seed as usize % 3)];
        }
        b
    }

    fn errors(a: &[[u8; 4]; 16], b: &[[u8; 4]; 16]) -> (f64, i32) {
        let mut rgb = 0f64;
        let mut amax = 0;
        for (p, q) in a.iter().zip(b) {
            for c in 0..3 {
                rgb += f64::from((i32::from(p[c]) - i32::from(q[c])).pow(2));
            }
            amax = amax.max((i32::from(p[3]) - i32::from(q[3])).abs());
        }
        ((rgb / 48.0).sqrt(), amax)
    }

    #[test]
    fn bc3_round_trips_closely() {
        for seed in 0..200 {
            let b = sample_block(seed);
            let (rms, amax) = errors(&b, &decode_bc3(&encode_bc3(&b)));
            assert!(rms < 6.0, "seed {seed}: rgb rms {rms}");
            // Two alpha classes in a block are the endpoints: exact.
            assert_eq!(amax, 0, "seed {seed}");
        }
    }

    #[test]
    fn etc2_round_trips_closely() {
        for seed in 0..200 {
            let b = sample_block(seed);
            let (rms, amax) = errors(&b, &decode_etc2_eac(&encode_etc2_eac(&b)));
            assert!(rms < 9.0, "seed {seed}: rgb rms {rms}");
            assert!(amax <= 4, "seed {seed}: alpha error {amax}");
        }
    }

    #[test]
    fn flat_blocks_are_exact_in_alpha_and_close_in_colour() {
        let b = [[90u8, 120, 60, 200]; 16];
        let (rms, amax) = errors(&b, &decode_bc3(&encode_bc3(&b)));
        assert!(rms < 4.0 && amax == 0, "bc3 {rms} {amax}");
        let (rms, amax) = errors(&b, &decode_etc2_eac(&encode_etc2_eac(&b)));
        assert!(rms < 4.0 && amax == 0, "etc2 {rms} {amax}");
    }

    #[test]
    fn mip_chain_reaches_one_texel() {
        let img = vec![128u8; 12 * 5 * 4];
        let levels = compress_srgba_mips(&img, 12, 5, CompressedFormat::Bc3Srgb);
        let sizes: Vec<usize> = levels.iter().map(Vec::len).collect();
        // 12x5, 6x2, 3x1, 1x1.
        assert_eq!(sizes, vec![3 * 2 * 16, 2 * 16, 16, 16]);
    }

    #[test]
    fn bc1_keeps_the_larger_end_first() {
        let mut bc3 = [0u8; 16];
        // Ends 1 and 2, all texels on the first.
        bc3[8..].copy_from_slice(&[1, 0, 2, 0, 0, 0, 0, 0]);
        assert_eq!(bc1_of(&bc3), [2, 0, 1, 0, 0x55, 0x55, 0x55, 0x55]);
        bc3[8..].copy_from_slice(&[2, 0, 1, 0, 9, 9, 9, 9]);
        assert_eq!(bc1_of(&bc3), [2, 0, 1, 0, 9, 9, 9, 9]);
        bc3[8..].copy_from_slice(&[2, 0, 2, 0, 255, 9, 9, 9]);
        assert_eq!(bc1_of(&bc3), [2, 0, 2, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn srgb_downsample_averages_in_linear_light() {
        // Black and white average to linear 0.5, which is sRGB 188.
        let img = [0, 0, 0, 0, 255, 255, 255, 255];
        let (out, w, h) = downsample_srgb(&img, 2, 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(&out[..3], &[188, 188, 188]);
        assert_eq!(out[3], 128);
    }
}
