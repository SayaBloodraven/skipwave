// The app icon, drawn rather than shipped as a file: a blue disc with a mast and two radio
// waves. Used for the window; on Linux for the PNGs of the desktop entry (desktop.rs); and on
// Windows built into skipwave-app.exe as its icon by build.rs, which includes this file.

/// RGBA pixels of the icon at `size` x `size`: with its waves when `on` (the modem running),
/// a bare mast when not.
pub fn icon_rgba(size: u32, on: bool) -> Vec<u8> {
    // Drawn on a 64-unit grid, scaled. Lines get at least about a pixel and a half, so the
    // mast and waves still read at 16 px (Explorer's lists, file dialogs).
    let k = size as f32 / 64.0;
    let line = |units: f32| (units * k).max(1.5) / 2.0;
    let (cx, cy) = (32.0 * k, 39.0 * k);
    let mut px = vec![0u8; (size * size * 4) as usize];
    let bg = [31.0, 111.0, 235.0];
    // Coverage of a pixel at distance `d` from a shape's edge (negative inside), anti-aliased.
    let cover = |d: f32| (0.5 - d).clamp(0.0, 1.0);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let disc = cover(((fx - 32.0 * k).powi(2) + (fy - 32.0 * k).powi(2)).sqrt() - 31.0 * k);
            if disc == 0.0 {
                continue;
            }
            let r = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            // The waves: two arcs over the mast, opening 55 degrees either side of straight up.
            let above = on && fy < cy && (fx - cx).abs() < (cy - fy) * 1.43;
            let arc = |radius: f32| if above { cover((r - radius * k).abs() - line(4.0)) } else { 0.0 };
            let tip = cover(r - (4.5 * k).max(1.5));
            let mast = if fy > cy && fy < 55.0 * k { cover((fx - cx).abs() - line(5.0)) } else { 0.0 };
            let w = arc(9.0).max(arc(16.0)).max(tip).max(mast);
            let i = ((y * size + x) * 4) as usize;
            for c in 0..3 {
                px[i + c] = (bg[c] * (1.0 - w) + 255.0 * w) as u8;
            }
            px[i + 3] = (disc * 255.0) as u8;
        }
    }
    px
}

/// An RGBA image as a PNG (uncompressed deflate blocks: the icons are small).
#[allow(dead_code)] // (not every platform's build writes PNGs)
pub fn png(size: u32, rgba: &[u8]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }
    let row = size as usize * 4;
    let mut raw = Vec::with_capacity((row + 1) * size as usize);
    for y in 0..size as usize {
        raw.push(0); // filter: none
        raw.extend_from_slice(&rgba[y * row..(y + 1) * row]);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = size.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// The sizes Windows asks an icon for: lists and dialogs, the taskbar, large and extra large
/// icons (with display scaling in between).
#[allow(dead_code)]
pub const ICO_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

/// The icon as a classic .ico bitmap: 32-bit BGRA, bottom row first, then an all-clear 1-bit
/// mask (the alpha channel does the work). Every Windows program reads these; PNG images
/// in an .ico are only for 256 px.
#[allow(dead_code)]
fn dib(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mask_row = size.div_ceil(32) * 4;
    let mut out = Vec::new();
    for v in [40u32, size, size * 2] {
        out.extend_from_slice(&v.to_le_bytes()); // header size, width, height (image + mask)
    }
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    let image = size * size * 4;
    for v in [0u32, image + mask_row * size, 0, 0, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes()); // no compression, data size, unused
    }
    for y in (0..size as usize).rev() {
        for p in rgba[y * size as usize * 4..(y + 1) * size as usize * 4].chunks(4) {
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    out.resize(out.len() + (mask_row * size) as usize, 0);
    out
}

/// A Windows .ico holding the icon at each of `sizes`: bitmaps, and PNG for 256 px.
#[allow(dead_code)]
pub fn ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&s| if s >= 256 { png(s, &icon_rgba(s, true)) } else { dib(s, &icon_rgba(s, true)) })
        .collect();
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (&s, img) in sizes.iter().zip(&images) {
        let dim = if s >= 256 { 0 } else { s as u8 }; // (0 means 256)
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += img.len();
    }
    for img in images {
        out.extend_from_slice(&img);
    }
    out
}
