use crate::thumb::model::ThumbFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImageDimensions {
    pub width: u32,
    pub height: u32,
}

pub fn parse_image_dimensions(data: &[u8], fmt: ThumbFormat) -> ImageDimensions {
    match fmt {
        ThumbFormat::Png => parse_png_dimensions(data),
        ThumbFormat::Jpeg => parse_jpeg_dimensions(data),
        ThumbFormat::Webp => parse_webp_dimensions(data),
        ThumbFormat::Jxl => ImageDimensions::default(),
    }
}

fn read_be16(data: &[u8], off: usize) -> u32 {
    ((data[off] as u32) << 8) | data[off + 1] as u32
}

fn read_be32(data: &[u8], off: usize) -> u32 {
    ((data[off] as u32) << 24)
        | ((data[off + 1] as u32) << 16)
        | ((data[off + 2] as u32) << 8)
        | data[off + 3] as u32
}

fn read_le16(data: &[u8], off: usize) -> u32 {
    data[off] as u32 | ((data[off + 1] as u32) << 8)
}

fn read_le24(data: &[u8], off: usize) -> u32 {
    data[off] as u32 | ((data[off + 1] as u32) << 8) | ((data[off + 2] as u32) << 16)
}

fn parse_png_dimensions(data: &[u8]) -> ImageDimensions {
    if data.len() < 24 {
        return ImageDimensions::default();
    }
    if &data[0..4] != b"\x89PNG" || &data[12..16] != b"IHDR" {
        return ImageDimensions::default();
    }
    ImageDimensions {
        width: read_be32(data, 16),
        height: read_be32(data, 20),
    }
}

fn is_jpeg_sof_marker(m: u8) -> bool {
    matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF)
}

fn parse_jpeg_dimensions(data: &[u8]) -> ImageDimensions {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return ImageDimensions::default();
    }
    let mut i = 2usize;
    while i + 3 < data.len() {
        if data[i] != 0xFF {
            return ImageDimensions::default();
        }
        while i < data.len() && data[i] == 0xFF {
            i += 1;
        }
        if i >= data.len() || data[i] == 0xD9 || data[i] == 0xDA {
            break;
        }
        let marker = data[i];
        i += 1;
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if i + 1 >= data.len() {
            break;
        }
        let seg_len = read_be16(data, i) as usize;
        if seg_len < 2 || i + seg_len > data.len() {
            break;
        }
        if is_jpeg_sof_marker(marker) && seg_len >= 7 {
            return ImageDimensions {
                width: read_be16(data, i + 5),
                height: read_be16(data, i + 3),
            };
        }
        i += seg_len;
    }
    ImageDimensions::default()
}

fn parse_webp_dimensions(data: &[u8]) -> ImageDimensions {
    if data.len() < 30 {
        return ImageDimensions::default();
    }
    if &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return ImageDimensions::default();
    }
    match &data[12..16] {
        b"VP8 " => ImageDimensions {
            width: read_le16(data, 26) & 0x3FFF,
            height: read_le16(data, 28) & 0x3FFF,
        },
        b"VP8L" if data[20] == 0x2F => {
            let b0 = data[21] as u32;
            let b1 = data[22] as u32;
            let b2 = data[23] as u32;
            let b3 = data[24] as u32;
            ImageDimensions {
                width: (b0 | ((b1 & 0x3F) << 8)) + 1,
                height: ((b1 >> 6) | (b2 << 2) | ((b3 & 0x0F) << 10)) + 1,
            }
        }
        b"VP8X" => ImageDimensions {
            width: read_le24(data, 24) + 1,
            height: read_le24(data, 27) + 1,
        },
        _ => ImageDimensions::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_png_jpeg_webp_headers() {
        let png: [u8; 24] = [
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
            0, 0, 0x01, 0x00, 0, 0, 0x00, 0x80,
        ];
        assert_eq!(
            parse_image_dimensions(&png, ThumbFormat::Png),
            ImageDimensions {
                width: 256,
                height: 128
            }
        );

        let jpg: [u8; 11] = [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x07, 0x08, 0x00, 0xC8, 0x01, 0x2C];
        assert_eq!(
            parse_image_dimensions(&jpg, ThumbFormat::Jpeg),
            ImageDimensions {
                width: 300,
                height: 200
            }
        );

        let mut vp8 = [0u8; 30];
        vp8[0..4].copy_from_slice(b"RIFF");
        vp8[8..12].copy_from_slice(b"WEBP");
        vp8[12..16].copy_from_slice(b"VP8 ");
        vp8[26] = 64;
        vp8[28] = 48;
        assert_eq!(
            parse_image_dimensions(&vp8, ThumbFormat::Webp),
            ImageDimensions {
                width: 64,
                height: 48
            }
        );
    }
}
