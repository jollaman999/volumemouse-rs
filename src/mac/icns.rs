//! An .icns file, for build.rs. Pure arithmetic, tested on any OS.

/// Sizes of an icon and the types an .icns file has them under.
const TYPES: [(u32, &[u8; 4]); 5] = [
    (32, b"ic11"),
    (64, b"ic12"),
    (128, b"ic07"),
    (256, b"ic08"),
    (512, b"ic09"),
];

/// An .icns file of the RGBA rows `draw` gives for each size.
pub fn icns(draw: impl Fn(u32) -> Vec<u8>) -> Vec<u8> {
    let mut body = Vec::new();
    for (size, kind) in TYPES {
        chunk(&mut body, kind, &png(size, &draw(size)));
    }
    let mut out = Vec::new();
    chunk(&mut out, b"icns", &body);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(kind);
    out.extend_from_slice(&(data.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(data);
}

/// A square PNG, not compressed.
fn png(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut rows = Vec::new();
    for row in rgba.chunks_exact(size as usize * 4) {
        rows.push(0); // no filter
        rows.extend_from_slice(row);
    }
    let mut data = vec![0x78, 0x01];
    let mut blocks = rows.chunks(0xffff).peekable();
    while let Some(block) = blocks.next() {
        let len = block.len() as u16;
        data.push(u8::from(blocks.peek().is_none()));
        data.extend_from_slice(&len.to_le_bytes());
        data.extend_from_slice(&(!len).to_le_bytes());
        data.extend_from_slice(block);
    }
    data.extend_from_slice(&adler32(&rows).to_be_bytes());

    let mut header = Vec::new();
    header.extend_from_slice(&size.to_be_bytes());
    header.extend_from_slice(&size.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", &header), (b"IDAT", &data), (b"IEND", &Vec::new())] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let sum = crc32(&out[start..]);
        out.extend_from_slice(&sum.to_be_bytes());
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg()))
    })
}

fn adler32(data: &[u8]) -> u32 {
    let (a, b) = data.iter().fold((1, 0), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    b << 16 | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn images_read_back() {
        let draw = |size| crate::icon::speaker(size, [0, 0x78, 0xd4]);
        let file = icns(draw);
        let number = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((&file[..4], number(4)), (&b"icns"[..], file.len()));
        let mut at = 8;
        for (size, kind) in TYPES {
            assert_eq!(&file[at..at + 4], kind);
            let image = eframe::icon_data::from_png_bytes(&file[at + 8..at + number(at + 4)]).unwrap();
            assert_eq!((image.width, image.height), (size, size));
            assert!(image.rgba == draw(size));
            at += number(at + 4);
        }
        assert_eq!(at, file.len());
    }
}
