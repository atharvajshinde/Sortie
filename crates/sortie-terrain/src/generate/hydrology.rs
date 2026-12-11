//! Drainage: where water would flow, for placing streams' tree lines and
//! wet meadows.

/// D8 flow accumulation: every cell passes its water (one unit of rain plus
/// everything flowing in) to its steepest-descent neighbour among the eight.
/// Returns the number of upstream cells draining through each cell
/// (including itself), row-major. Cells with no lower neighbour (pits and the
/// map edge) keep their water.
pub(crate) fn flow_accumulation(h: &[f32], size: usize) -> Vec<f32> {
    let n = size * size;
    let mut order: Vec<u32> = (0..n as u32).collect();
    // Highest first, so every cell is finished before its receiver.
    order.sort_unstable_by(|&a, &b| h[b as usize].total_cmp(&h[a as usize]).then(a.cmp(&b)));
    let mut flow = vec![1.0f32; n];
    const DIAG: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let neighbours: [(i32, i32, f32); 8] = [
        (-1, -1, DIAG),
        (0, -1, 1.0),
        (1, -1, DIAG),
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (-1, 1, DIAG),
        (0, 1, 1.0),
        (1, 1, DIAG),
    ];
    for &k in &order {
        let k = k as usize;
        let (x, y) = ((k % size) as i32, (k / size) as i32);
        let mut best = None;
        let mut best_drop = 0.0f32;
        for &(dx, dy, w) in &neighbours {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                continue;
            }
            let m = ny as usize * size + nx as usize;
            let drop = (h[k] - h[m]) * w;
            if drop > best_drop {
                best_drop = drop;
                best = Some(m);
            }
        }
        if let Some(m) = best {
            flow[m] += flow[k];
        }
    }
    flow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valley_collects_the_flow() {
        // A V-shaped valley tilted towards +y: everything ends in the bottom
        // row of the centre column.
        let n = 9usize;
        let h: Vec<f32> = (0..n * n)
            .map(|k| {
                let (x, y) = ((k % n) as f32, (k / n) as f32);
                (x - 4.0).abs() * 3.0 + (8.0 - y)
            })
            .collect();
        let f = flow_accumulation(&h, n);
        let outlet = f[8 * n + 4];
        assert_eq!(
            outlet,
            (n * n) as f32,
            "all {} cells drain to the outlet",
            n * n
        );
        // Ridge cells only carry their own rain.
        assert_eq!(f[0], 1.0);
        // Flow grows downstream along the valley floor.
        for y in 1..n {
            assert!(f[y * n + 4] > f[(y - 1) * n + 4]);
        }
    }
}
