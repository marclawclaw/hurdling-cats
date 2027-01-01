//! Pictures as Basecamp and other people's apps can show them.
//!
//! Every file is decoded here and made anew, so that only files of our own making reach Basecamp's decoder, and nothing
//! that a camera wrote beside the picture, such as the place, reaches other people.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hurdling_cats_interface::contract::{Code, Error, NewImage, Result};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits, Rgb, RgbImage};
use std::io::Cursor;
use std::path::Path;

/// The largest file that is read to be sent.
const MAX_FILE: u64 = 50 << 20;
/// A picture of 60 megapixels takes 180 MiB.
const MAX_DECODED: u64 = 200 << 20;
const QUALITY: u8 = 85;

/// A picture's longest side in pixels and its file in bytes, at most.
struct Room {
    side: u32,
    bytes: usize,
}

/// Basecamp 0.4.2 holds 64 MiB of files for one app, 6 MiB and 4096 pixels a side each.
const SHOWN: Room = Room { side: 2048, bytes: 1 << 20 };
/// Fills a large screen, and Signal's server gets it within the minute it waits at half a megabit a second.
const SENT: Room = Room { side: 2560, bytes: 3 << 20 };

struct Made {
    format: ImageFormat,
    width: u32,
    height: u32,
    file: Vec<u8>,
}

/// A data URL of a file in base64.
pub fn shown(data: &str) -> Result<String> {
    let file = STANDARD.decode(data).map_err(|_| Error::new(Code::Failed, "the picture's file is damaged"))?;
    let made = make(&file, SHOWN)?;
    Ok(format!("data:{};base64,{}", made.format.to_mime_type(), STANDARD.encode(made.file)))
}

pub fn to_send(path: &Path) -> Result<NewImage> {
    let unreadable = |e: std::io::Error| Error::new(Code::NotFound, format!("can't read the file: {e}"));
    let about = std::fs::metadata(path).map_err(unreadable)?;
    if !about.is_file() {
        return Err(Error::new(Code::Invalid, "not a file"));
    }
    if about.len() > MAX_FILE {
        return Err(Error::new(Code::Invalid, format!("the file is larger than {} MB", MAX_FILE >> 20)));
    }
    let made = make(&std::fs::read(path).map_err(unreadable)?, SENT)?;
    let stem = path.file_stem().map_or("picture".into(), |s| s.to_string_lossy());
    Ok(NewImage {
        name: format!("{stem}.{}", if made.format == ImageFormat::Png { "png" } else { "jpg" }),
        mime: made.format.to_mime_type().into(),
        width: made.width,
        height: made.height,
        data: STANDARD.encode(made.file),
    })
}

fn make(file: &[u8], room: Room) -> Result<Made> {
    let broken = |e| Error::new(Code::Failed, format!("can't read the picture: {e}"));
    let mut reader = ImageReader::new(Cursor::new(file)).with_guessed_format().map_err(|e| broken(e.into()))?;
    let Some(source) = reader.format().filter(ImageFormat::reading_enabled) else {
        return Err(Error::new(Code::NotPossible, "only JPEG, PNG, GIF and WebP pictures work here"));
    };
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(broken)?;
    if decoder.total_bytes() > MAX_DECODED {
        return Err(Error::new(Code::NotPossible, "the picture has too many pixels"));
    }
    let upright = decoder.orientation().map_err(broken)?;
    // Without the profile, the colours of a phone's photos turn pale. A grey or CMYK one says nothing of the RGB made here.
    let profile = decoder.icc_profile().ok().flatten().filter(|p| p.get(16..20) == Some(b"RGB "));
    let mut picture = DynamicImage::from_decoder(decoder).map_err(broken)?;
    if picture.width().max(picture.height()) > room.side {
        picture = scaled(&picture, room.side);
    }
    picture.apply_orientation(upright);

    if source != ImageFormat::Jpeg {
        let file = png(&picture, profile.clone()).map_err(broken)?;
        if file.len() <= room.bytes {
            return Ok(Made { format: ImageFormat::Png, width: picture.width(), height: picture.height(), file });
        }
    }
    let mut picture = DynamicImage::from(on_white(picture));
    loop {
        let file = jpeg(&picture, profile.clone()).map_err(broken)?;
        if file.len() <= room.bytes {
            return Ok(Made { format: ImageFormat::Jpeg, width: picture.width(), height: picture.height(), file });
        }
        picture = scaled(&picture, picture.width().max(picture.height()) * 3 / 4);
    }
}

fn scaled(picture: &DynamicImage, side: u32) -> DynamicImage {
    picture.resize(side, side, image::imageops::FilterType::Triangle)
}

fn png(picture: &DynamicImage, profile: Option<Vec<u8>>) -> image::ImageResult<Vec<u8>> {
    let mut file = Vec::new();
    let mut encoder = PngEncoder::new_with_quality(&mut file, CompressionType::Default, FilterType::Adaptive);
    if let Some(profile) = profile {
        let _ = encoder.set_icc_profile(profile);
    }
    if picture.color().has_alpha() {
        picture.to_rgba8().write_with_encoder(encoder)?;
    } else {
        picture.to_rgb8().write_with_encoder(encoder)?;
    }
    Ok(file)
}

fn jpeg(picture: &DynamicImage, profile: Option<Vec<u8>>) -> image::ImageResult<Vec<u8>> {
    let mut file = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut file, QUALITY);
    if let Some(profile) = profile {
        let _ = encoder.set_icc_profile(profile);
    }
    picture.write_with_encoder(encoder)?;
    Ok(file)
}

fn on_white(picture: DynamicImage) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.into_rgb8();
    }
    let see_through = picture.into_rgba8();
    RgbImage::from_fn(see_through.width(), see_through.height(), |x, y| {
        let [r, g, b, a] = see_through.get_pixel(x, y).0;
        let over = |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
        Rgb([over(r), over(g), over(b)])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::metadata::Orientation;
    use image::{Rgba, RgbaImage};

    fn encoded(picture: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        picture.into().write_to(&mut file, format).unwrap();
        file.into_inner()
    }

    /// Red on the left, blue on the right.
    fn halves(width: u32, height: u32) -> RgbImage {
        RgbImage::from_fn(width, height, |x, _| if x < width / 2 { Rgb([250, 0, 0]) } else { Rgb([0, 0, 250]) })
    }

    /// Compresses badly.
    fn noise(width: u32, height: u32) -> RgbImage {
        let mut seed = 1u32;
        RgbImage::from_fn(width, height, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [_, r, g, b] = seed.to_le_bytes();
            Rgb([r, g, b])
        })
    }

    /// A JPEG as a phone writes one held sideways, with something private beside the picture.
    fn sideways(picture: RgbImage) -> Vec<u8> {
        let plain = encoded(picture, ImageFormat::Jpeg);
        // One big-endian IFD: orientation 6, and a description that says "secret".
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x02".to_vec();
        exif.extend(b"\x01\x0e\0\x02\0\0\0\x07\0\0\0\x26");
        exif.extend(b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0");
        exif.extend(b"\0\0\0\0secret\0");
        let mut file = plain[..2].to_vec();
        file.extend(b"\xff\xe1");
        file.extend((exif.len() as u16 + 2).to_be_bytes());
        file.extend(exif);
        file.extend(&plain[2..]);
        file
    }

    fn look(made: &Made) -> DynamicImage {
        let picture = image::load_from_memory_with_format(&made.file, made.format).unwrap();
        assert_eq!((picture.width(), picture.height()), (made.width, made.height));
        picture
    }

    #[test]
    fn every_format_becomes_one_that_basecamp_shows() {
        for (format, becomes) in [
            (ImageFormat::Png, ImageFormat::Png),
            (ImageFormat::Gif, ImageFormat::Png),
            (ImageFormat::WebP, ImageFormat::Png),
            (ImageFormat::Jpeg, ImageFormat::Jpeg),
        ] {
            let source = if format == ImageFormat::Gif {
                encoded(DynamicImage::from(halves(40, 20)).to_rgba8(), format)
            } else {
                encoded(halves(40, 20), format)
            };
            let url = shown(&STANDARD.encode(source)).unwrap();
            let data = url.strip_prefix(&format!("data:{};base64,", becomes.to_mime_type())).unwrap();
            let seen = image::load_from_memory(&STANDARD.decode(data).unwrap()).unwrap().to_rgb8();
            assert_eq!(seen.dimensions(), (40, 20));
            assert!(seen.get_pixel(2, 2)[0] > 200 && seen.get_pixel(37, 2)[2] > 200, "{format:?}");
        }
    }

    #[test]
    fn a_photo_is_upright_and_says_nothing_else() {
        let photo = sideways(halves(60, 40));
        assert!(photo.windows(6).any(|w| w == b"secret"));
        let mut decoder = ImageReader::new(Cursor::new(&photo)).with_guessed_format().unwrap().into_decoder().unwrap();
        assert_eq!(decoder.orientation().unwrap(), Orientation::Rotate90);
        let made = make(&photo, SENT).unwrap();
        assert!(!made.file.windows(4).any(|w| w == b"Exif" || w == b"secr"));
        let seen = look(&made).to_rgb8();
        assert_eq!(seen.dimensions(), (40, 60));
        assert!(seen.get_pixel(20, 5)[0] > 200, "red was on the left, so it is on top now");
        assert!(seen.get_pixel(20, 55)[2] > 200);
    }

    #[test]
    fn what_is_too_large_gets_smaller_until_it_fits() {
        let made = make(&encoded(noise(3000, 1500), ImageFormat::Png), SHOWN).unwrap();
        assert!(made.file.len() <= SHOWN.bytes);
        assert_eq!(made.format, ImageFormat::Jpeg);
        assert!(made.width <= SHOWN.side && made.width.abs_diff(2 * made.height) <= 2, "{}x{}", made.width, made.height);
        let made = make(&encoded(halves(6000, 30), ImageFormat::Png), SHOWN).unwrap();
        assert_eq!((made.format, made.width, made.height), (ImageFormat::Png, 2048, 10));
    }

    #[test]
    fn what_is_see_through_stays_so_or_turns_white() {
        let clear = RgbaImage::from_pixel(8, 8, Rgba([0, 0, 0, 0]));
        let made = make(&encoded(clear.clone(), ImageFormat::Png), SHOWN).unwrap();
        assert_eq!(look(&made).to_rgba8().get_pixel(4, 4)[3], 0);
        assert_eq!(on_white(clear.into()).get_pixel(4, 4).0, [255, 255, 255]);
    }

    #[test]
    fn a_photo_keeps_its_colour_profile() {
        let mut profile = vec![0u8; 200];
        profile[16..20].copy_from_slice(b"RGB ");
        for (space, kept) in [(b"RGB ", true), (b"CMYK", false)] {
            profile[16..20].copy_from_slice(space);
            for file in [jpeg(&halves(8, 8).into(), Some(profile.clone())), png(&halves(8, 8).into(), Some(profile.clone()))] {
                let made = make(&file.unwrap(), SENT).unwrap();
                let mut decoder = ImageReader::with_format(Cursor::new(&made.file), made.format).into_decoder().unwrap();
                assert_eq!(decoder.icc_profile().unwrap(), kept.then(|| profile.clone()));
            }
        }
    }

    #[test]
    fn damaged_files_are_an_error() {
        for format in [ImageFormat::Png, ImageFormat::Gif, ImageFormat::WebP, ImageFormat::Jpeg] {
            let whole = encoded(DynamicImage::from(halves(24, 16)).to_rgb8(), format);
            for at in 0..whole.len() {
                let _ = make(&whole[..at], SHOWN);
                for bit in [0x01, 0x80, 0xff] {
                    let mut file = whole.clone();
                    file[at] ^= bit;
                    let _ = make(&file, SHOWN);
                }
            }
            assert!(make(&whole[..whole.len() / 4], SHOWN).is_err(), "{format:?}");
        }
        assert_eq!(make(b"\0\0\0\x18ftypheic\0\0\0\0", SHOWN).err().unwrap().code, Code::NotPossible);
        assert_eq!(shown("not base64").unwrap_err().code, Code::Failed);
    }

    #[test]
    fn a_bomb_is_refused() {
        // A PNG whose header says 60000 x 60000.
        let mut file = encoded(halves(4, 4), ImageFormat::Png);
        file[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
        let sum = crc(&file[12..29]);
        file[29..33].copy_from_slice(&sum.to_be_bytes());
        assert!(make(&file, SHOWN).err().unwrap().message.contains("too many pixels"));
    }

    fn crc(data: &[u8]) -> u32 {
        !data.iter().fold(!0u32, |mut sum, byte| {
            sum ^= u32::from(*byte);
            (0..8).for_each(|_| sum = if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 });
            sum
        })
    }

    #[test]
    fn only_a_file_of_a_picture_can_be_sent() {
        let dir = std::env::temp_dir().join(format!("hc-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("my cat.webp");
        std::fs::write(&path, encoded(halves(40, 20), ImageFormat::WebP)).unwrap();
        let made = to_send(&path).unwrap();
        assert_eq!((made.name.as_str(), made.mime.as_str(), made.width, made.height), ("my cat.png", "image/png", 40, 20));
        std::fs::write(dir.join("notes.txt"), "hello").unwrap();
        assert_eq!(to_send(&dir.join("notes.txt")).unwrap_err().code, Code::NotPossible);
        assert_eq!(to_send(&dir).unwrap_err().code, Code::Invalid);
        assert_eq!(to_send(&dir.join("none.png")).unwrap_err().code, Code::NotFound);
        std::fs::File::create(dir.join("huge.png")).unwrap().set_len(MAX_FILE + 1).unwrap();
        assert_eq!(to_send(&dir.join("huge.png")).unwrap_err().code, Code::Invalid);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
