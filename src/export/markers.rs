//! Carries the colour profile of the source files into a joined JPEG (design D72). The join writes the
//! blocks only, so the ICC profile (APP2 segments) of the scans would be lost. Pure code: no UI types.

const ICC_ID: &[u8] = b"ICC_PROFILE\0";

/// What the scans say about their colour profile.
#[derive(Debug, PartialEq, Eq)]
pub enum Icc {
    /// No scan has a profile.
    None,
    /// Every scan has this profile: the APP2 segments, whole (marker, length, data), in file order.
    Same(Vec<u8>),
    /// The scans differ (or only some have one): no single profile fits the joined image.
    Differ,
}

/// The ICC profile segments of one JPEG file, whole, in file order, joined into one byte string.
fn icc_of(jpeg: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if jpeg.get(..2) != Some(&[0xFF, 0xD8][..]) {
        return out;
    }
    let mut i = 2usize;
    while i + 4 <= jpeg.len() {
        if jpeg[i] != 0xFF {
            break;
        }
        let m = jpeg[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            break;
        }
        if m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]));
        let end = i + 2 + len;
        if len < 2 || end > jpeg.len() {
            break;
        }
        if m == 0xE2 && jpeg[i + 4..end].starts_with(ICC_ID) {
            out.extend_from_slice(&jpeg[i..end]);
        }
        i = end;
    }
    out
}

/// The profile all `files` share.
pub fn common(files: &[&[u8]]) -> Icc {
    let mut all = files.iter().map(|f| icc_of(f));
    let Some(first) = all.next() else { return Icc::None };
    if all.any(|o| o != first) {
        return Icc::Differ;
    }
    if first.is_empty() { Icc::None } else { Icc::Same(first) }
}

/// `jpeg` with the profile segments after its JFIF header (or right after the start marker). A file that
/// already holds a profile, or is not a JPEG, comes back unchanged.
pub fn put(jpeg: Vec<u8>, segments: &[u8]) -> Vec<u8> {
    if segments.is_empty() || jpeg.get(..2) != Some(&[0xFF, 0xD8][..]) || !icc_of(&jpeg).is_empty() {
        return jpeg;
    }
    let mut at = 2usize;
    if jpeg.len() >= at + 4 && jpeg[at] == 0xFF && jpeg[at + 1] == 0xE0 {
        let end = at + 2 + usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        if end <= jpeg.len() {
            at = end;
        }
    }
    let mut out = Vec::with_capacity(jpeg.len() + segments.len());
    out.extend_from_slice(&jpeg[..at]);
    out.extend_from_slice(segments);
    out.extend_from_slice(&jpeg[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(m: u8, data: &[u8]) -> Vec<u8> {
        let mut v = vec![0xFF, m];
        v.extend_from_slice(&((data.len() + 2) as u16).to_be_bytes());
        v.extend_from_slice(data);
        v
    }

    fn file(parts: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8];
        for p in parts {
            v.extend_from_slice(p);
        }
        v.extend_from_slice(&[0xFF, 0xDA, 0, 2, 1, 2, 3, 0xFF, 0xD9]);
        v
    }

    fn icc(tag: u8) -> Vec<u8> {
        let mut d = ICC_ID.to_vec();
        d.extend_from_slice(&[1, 1, tag]);
        seg(0xE2, &d)
    }

    #[test]
    fn finds_profile_and_skips_other_segments() {
        let a = file(&[seg(0xE0, b"JFIF\0xx"), seg(0xE1, b"Exif\0\0yy"), icc(7), seg(0xFE, b"hi")]);
        assert_eq!(icc_of(&a), icc(7));
        assert_eq!(common(&[&a, &a]), Icc::Same(icc(7)));
    }

    #[test]
    fn same_differ_none() {
        let a = file(&[icc(1)]);
        let b = file(&[icc(2)]);
        let n = file(&[seg(0xE0, b"JFIF\0xx")]);
        assert_eq!(common(&[&a, &b]), Icc::Differ);
        assert_eq!(common(&[&a, &n]), Icc::Differ);
        assert_eq!(common(&[&n, &n]), Icc::None);
        assert_eq!(common(&[]), Icc::None);
    }

    #[test]
    fn put_after_jfif_and_once() {
        let jfif = seg(0xE0, b"JFIF\0xx");
        let out = file(&[jfif.clone(), seg(0xDB, &[0; 5])]);
        let with = put(out.clone(), &icc(3));
        let mut want = vec![0xFF, 0xD8];
        want.extend_from_slice(&jfif);
        want.extend_from_slice(&icc(3));
        want.extend_from_slice(&seg(0xDB, &[0; 5]));
        want.extend_from_slice(&[0xFF, 0xDA, 0, 2, 1, 2, 3, 0xFF, 0xD9]);
        assert_eq!(with, want);
        assert_eq!(put(with.clone(), &icc(4)), with);
        assert_eq!(put(out.clone(), &[]), out);
    }

    #[test]
    fn put_without_jfif_and_bad_input() {
        let out = file(&[seg(0xDB, &[0; 5])]);
        assert_eq!(&put(out.clone(), &icc(3))[2..4], &[0xFF, 0xE2]);
        assert_eq!(put(vec![1, 2, 3], &icc(3)), vec![1, 2, 3]);
        assert!(icc_of(&[0xFF, 0xD8, 0xFF, 0xE2, 0xFF, 0xFF, 1]).is_empty());
    }
}
