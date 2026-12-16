//! The sheet's own edge on a bed as white as the paper: a faint thin line near a border, or a blank
//! bar at it (html `afEdgeCutL`, 3263-3296).

/// Pixels to cut from each side (left, top, right, bottom) of the `sw` x `sh` grey copy. 0: nothing found.
pub fn cuts(luma: &[u8], sw: usize, sh: usize) -> [usize; 4] {
    let mut out = [0; 4];
    for (side, slot) in out.iter_mut().enumerate() {
        let upright = side % 2 == 0;
        let (dim, per) = if upright { (sw, sh) } else { (sh, sw) };
        let n = (dim / 2).min((dim as f64 * 0.18).round() as usize);
        let (a0, a1) = ((per as f64 * 0.15).round() as usize, (per as f64 * 0.85).round() as usize);
        let len = a1.saturating_sub(a0);
        if n < 20 || len < 20 {
            continue;
        }
        // per line from the border inwards: share of marked pixels, mean grey
        let (mut share, mut mean) = (vec![0.0f64; n], vec![0.0f64; n]);
        for i in 0..n {
            let (mut count, mut sum) = (0usize, 0u64);
            for k in a0..a1 {
                let v = match side {
                    0 => luma[k * sw + i],
                    1 => luma[i * sw + k],
                    2 => luma[k * sw + sw - 1 - i],
                    _ => luma[(sh - 1 - i) * sw + k],
                };
                sum += u64::from(v);
                count += usize::from(v < 251);
            }
            share[i] = count as f64 / len as f64;
            mean[i] = sum as f64 / len as f64;
        }
        let Some(first) = share.iter().position(|&f| f >= 0.12) else {
            continue;
        };
        // something lies outside it: that is content, not the page edge
        if first > 0 && share[..first].iter().sum::<f64>() / first as f64 >= 0.04 {
            continue;
        }
        let line = ((dim as f64 * 0.009).round() as usize).max(8);
        let (mut k, mut darkest) = (first, 255.0f64);
        while k < n && k < first + line && share[k] >= 0.06 {
            darkest = darkest.min(mean[k]);
            k += 1;
        }
        let cut = if k - first >= line {
            // dense from the border on: the blank bar beside the sheet
            if first as f64 > dim as f64 * 0.03 {
                continue;
            }
            first + ((dim as f64 * 0.003).round() as usize).max(4)
        } else {
            // thin line: must be faint, a drawing's own frame is much darker
            if darkest < 215.0 {
                continue;
            }
            k + ((dim as f64 * 0.002).round() as usize).max(2)
        };
        if cut as f64 > dim as f64 * 0.2 {
            continue;
        }
        *slot = cut;
    }
    out
}
