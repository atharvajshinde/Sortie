//! Row-parallel loops over rasters with scoped standard-library threads.
//!
//! Generation and bakes compute each output texel independently, so a raster
//! is split into contiguous bands of rows, one per worker. Results do not
//! depend on the number of threads.

/// Number of worker threads to use.
pub fn workers() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get())
}

/// Fills `out` (row-major, `width` texels per row) by calling
/// `f(row, row_slice)` for every row, spread over all cores.
pub fn for_each_row<T: Send>(out: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    if width == 0 || out.is_empty() {
        return;
    }
    let rows = out.len() / width;
    let per = rows.div_ceil(workers()).max(1);
    std::thread::scope(|s| {
        for (band, chunk) in out.chunks_mut(per * width).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (k, row) in chunk.chunks_mut(width).enumerate() {
                    f(band * per + k, row);
                }
            });
        }
    });
}

/// Builds a `width * height` raster with `f(x, y)` per texel, in parallel.
pub fn map_raster<T: Send + Copy + Default>(
    width: usize,
    height: usize,
    f: impl Fn(usize, usize) -> T + Sync,
) -> Vec<T> {
    let mut out = vec![T::default(); width * height];
    for_each_row(&mut out, width, |y, row| {
        for (x, v) in row.iter_mut().enumerate() {
            *v = f(x, y);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_every_texel_once_in_order() {
        let v = map_raster(7, 13, |x, y| (y * 7 + x) as u32);
        assert_eq!(v, (0..91).collect::<Vec<u32>>());
        let mut empty: Vec<u8> = Vec::new();
        for_each_row(&mut empty, 4, |_, _| {});
    }
}
