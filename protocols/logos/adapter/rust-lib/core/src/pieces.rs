//! A picture or a file as messages that are each small enough for the mixnet, by Logos' Message Segmentation (LIP 243).
//! What is cut up is a line of JSON that describes it, then the file. In names here, a picture is any of them.

use base64::prelude::{Engine, BASE64_STANDARD};
use hurdling_cats_interface::contract::NewImage;
use prost::Message;
use serde::{Deserialize, Serialize};
use sha3::{Digest, Keccak256};
use std::collections::BTreeMap;

/// The largest file sent, in bytes. To be raised once losses and timing on the real network are known.
pub const MAX_FILE: usize = 40 << 10;
/// How much of the whole is in a piece. A message has about 1,400 bytes for its content, once it names the ten before
/// it, and the piece's own fields and the content type take about 110. Anything larger is sent without the mixnet.
const PIECE: usize = 1200;
/// The first piece also names the message that the picture answers.
const FIRST: usize = PIECE - 80;
/// As the LIP recommends.
const MAX_PIECES: usize = 256;
/// The largest whole that is put together. Others may cut larger ones than we do.
const MAX_WHOLE: usize = MAX_PIECES * 4096;

/// Told apart by the content type of their pieces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    /// Also a voice message, which is a file that has a duration.
    File,
}

impl Kind {
    pub fn content_type(self) -> &'static str {
        match self {
            Kind::Image => "application/x-hurdling-cats-image",
            Kind::File => "application/x-hurdling-cats-file",
        }
    }

    pub fn of(content_type: &str) -> Option<Kind> {
        [Kind::Image, Kind::File].into_iter().find(|k| k.content_type() == content_type)
    }
}

#[derive(Clone, PartialEq, Message)]
struct Segment {
    #[prost(bytes = "vec", tag = "1")]
    hash: Vec<u8>,
    #[prost(uint32, tag = "2")]
    length: u32,
    #[prost(uint32, tag = "3")]
    index: u32,
    #[prost(uint32, tag = "4")]
    count: u32,
    #[prost(uint32, optional, tag = "5")]
    parity_count: Option<u32>,
    #[prost(bool, tag = "6")]
    is_parity: bool,
    #[prost(bytes = "vec", tag = "7")]
    payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct About {
    pub name: String,
    pub mime: String,
    /// Always there for an image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Only there for a voice message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
    /// Tells apart two sendings of the same picture.
    pub id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub kind: Kind,
    pub about: About,
    /// In base64.
    pub file: String,
}

impl Picture {
    /// The size of its file.
    pub fn bytes(&self) -> usize {
        self.file.len() / 4 * 3 - self.file.bytes().rev().take_while(|b| *b == b'=').count()
    }

    pub fn called(&self) -> &'static str {
        match self.kind {
            Kind::Image => "picture",
            Kind::File if self.about.duration_ms.is_some() => "voice message",
            Kind::File => "file",
        }
    }
}

fn hash(whole: &[u8]) -> Vec<u8> {
    Keccak256::digest(whole).to_vec()
}

/// A picture ready to go: what names it on both sides, and its pieces.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub name: String,
    pub pieces: Vec<Vec<u8>>,
}

pub fn cut(picture: &Picture) -> Option<Cut> {
    let mut whole = serde_json::to_vec(&picture.about).ok()?;
    whole.push(b'\n');
    whole.extend(BASE64_STANDARD.decode(&picture.file).ok()?);
    let (first, rest) = whole.split_at(whole.len().min(FIRST));
    let count = 1 + rest.len().div_ceil(PIECE);
    if count > MAX_PIECES {
        return None;
    }
    let hash = hash(&whole);
    let segment = |(index, payload): (usize, &[u8])| {
        Segment {
            hash: hash.clone(),
            length: whole.len() as u32,
            index: index as u32,
            count: count as u32,
            parity_count: None,
            is_parity: false,
            payload: payload.to_vec(),
        }
        .encode_to_vec()
    };
    Some(Cut { name: name(&hash), pieces: std::iter::once(first).chain(rest.chunks(PIECE)).enumerate().map(segment).collect() })
}

fn name(hash: &[u8]) -> String {
    hash.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// A piece that arrived.
pub struct Piece(Segment);

impl Piece {
    pub fn read(bytes: &[u8]) -> Option<Piece> {
        let s = Segment::decode(bytes).ok()?;
        let of_its_type = if s.is_parity { s.parity_count.unwrap_or(0) } else { s.count };
        let all = s.count as usize + s.parity_count.unwrap_or(0) as usize;
        let valid = s.hash.len() == 32 && s.count >= 1 && all <= MAX_PIECES && s.index < of_its_type;
        (valid && s.length as usize <= MAX_WHOLE && s.payload.len() <= s.length as usize).then_some(Piece(s))
    }

    /// Which of the picture's pieces it is. None if it only helps to restore others.
    pub fn index(&self) -> Option<u32> {
        (!self.0.is_parity).then_some(self.0.index)
    }

    /// What the pieces of one picture have in common.
    pub fn set(&self) -> String {
        format!("{}-{}-{}-{}", name(&self.0.hash), self.0.length, self.0.count, self.0.parity_count.unwrap_or(0))
    }
}

/// The pieces of one picture, as far as they arrived.
pub struct Pieces {
    pub kind: Kind,
    hash: Vec<u8>,
    length: usize,
    count: usize,
    held: BTreeMap<u32, Vec<u8>>,
    /// Put together, or proof that it can't be.
    whole: Option<Option<Picture>>,
}

impl Pieces {
    pub fn new(kind: Kind, first: &Piece) -> Pieces {
        let s = &first.0;
        Pieces { kind, hash: s.hash.clone(), length: s.length as usize, count: s.count as usize, held: BTreeMap::new(), whole: None }
    }

    /// Parity is not read: a picture needs all its data. The LIP lets a receiver do that where nobody sends parity.
    pub fn add(&mut self, piece: Piece) {
        if self.whole.is_some() || piece.0.is_parity {
            return;
        }
        self.held.entry(piece.0.index).or_insert(piece.0.payload);
        if self.held.len() == self.count {
            self.whole = Some(self.join());
            self.held.clear();
        }
    }

    fn join(&self) -> Option<Picture> {
        let whole: Vec<u8> = self.held.values().flatten().copied().collect();
        if whole.len() != self.length || hash(&whole) != self.hash {
            return None;
        }
        let line = whole.iter().position(|b| *b == b'\n')?;
        let about = serde_json::from_slice(&whole[..line]).ok()?;
        Some(Picture { kind: self.kind, about, file: BASE64_STANDARD.encode(&whole[line + 1..]) })
    }

    /// What is matched with our own: see `Cut::name`.
    pub fn name(&self) -> String {
        name(&self.hash)
    }

    pub fn picture(&self) -> Option<&Picture> {
        self.whole.as_ref()?.as_ref()
    }

    /// It is all here, and isn't a picture.
    pub fn broken(&self) -> bool {
        self.whole == Some(None)
    }

    /// How many are here, and of how many.
    pub fn progress(&self) -> (usize, usize) {
        (if self.whole.is_some() { self.count } else { self.held.len() }, self.count)
    }
}

/// Makes the file small enough to send, or says why it can't.
pub fn shrink(image: NewImage) -> Result<NewImage, String> {
    let file = BASE64_STANDARD.decode(&image.data).map_err(|_| "this picture can't be read".to_string())?;
    if file.len() <= MAX_FILE {
        return Ok(image);
    }
    let whole = image::load_from_memory(&file).map_err(|e| format!("this picture can't be read: {e}"))?;
    // JPEG has no transparency, and would show what is under it.
    let mut flat = image::RgbaImage::from_pixel(whole.width(), whole.height(), image::Rgba([255; 4]));
    image::imageops::overlay(&mut flat, &whole.to_rgba8(), 0, 0);
    let flat = image::DynamicImage::ImageRgba8(flat).to_rgb8();
    let (w, h) = flat.dimensions();
    // Sharper at a smaller size reads better than large and smeared.
    for side in [1024, 800, 640, 480, 360, 240, 120] {
        let scale = (f64::from(side) / f64::from(w.max(h))).min(1.0);
        let to = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
        let small = image::imageops::resize(&flat, to(w), to(h), image::imageops::FilterType::Triangle);
        for quality in [75, 60, 45] {
            let mut out = Vec::new();
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
            small.write_with_encoder(encoder).map_err(|e| format!("this picture can't be made smaller: {e}"))?;
            if out.len() <= MAX_FILE {
                let name = format!("{}.jpg", image.name.rsplit_once('.').map_or(image.name.as_str(), |(stem, _)| stem));
                return Ok(NewImage {
                    name,
                    mime: "image/jpeg".into(),
                    width: small.width(),
                    height: small.height(),
                    data: BASE64_STANDARD.encode(out),
                });
            }
        }
    }
    Err(format!("this picture can't be made small enough for Logos Chat, which takes {} KB", MAX_FILE >> 10))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(bytes: usize, id: &str) -> Picture {
        let file = (0..bytes as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect::<Vec<_>>();
        let about = About {
            name: "cat.jpg".into(),
            mime: "image/jpeg".into(),
            width: Some(4),
            height: Some(3),
            duration_ms: None,
            caption: "a\ncat".into(),
            id: id.into(),
        };
        Picture { kind: Kind::Image, about, file: BASE64_STANDARD.encode(file) }
    }

    fn join(pieces: impl IntoIterator<Item = Vec<u8>>) -> Pieces {
        let mut pieces = pieces.into_iter().map(|p| Piece::read(&p).unwrap());
        let first = pieces.next().unwrap();
        let mut set = Pieces::new(Kind::Image, &first);
        set.add(first);
        pieces.for_each(|p| set.add(p));
        set
    }

    #[test]
    fn any_order_and_twice() {
        let sent = picture(MAX_FILE, "1");
        let cut = cut(&sent).unwrap();
        assert_eq!(cut.pieces.len(), 35);
        // What one message can hold, less the content type and its envelope.
        assert!(cut.pieces.iter().all(|p| p.len() <= 1260), "{:?}", cut.pieces.iter().map(Vec::len).max());
        let mut mixed = cut.pieces.clone();
        mixed.reverse();
        mixed.extend_from_within(3..9);
        mixed.rotate_left(20);
        let got = join(mixed);
        assert_eq!(got.picture(), Some(&sent));
        assert_eq!(got.name(), cut.name);
    }

    #[test]
    fn a_missing_piece_is_no_picture() {
        let mut pieces = cut(&picture(5000, "1")).unwrap().pieces;
        pieces.remove(2);
        let n = pieces.len();
        let got = join(pieces);
        assert_eq!((got.picture(), got.broken(), got.progress()), (None, false, (n, n + 1)));
    }

    #[test]
    fn a_changed_piece_is_no_picture() {
        let mut pieces = cut(&picture(5000, "1")).unwrap().pieces;
        *pieces[1].last_mut().unwrap() ^= 1;
        let got = join(pieces);
        assert!(got.broken() && got.picture().is_none());
    }

    #[test]
    fn the_same_picture_twice_is_two() {
        assert_ne!(cut(&picture(10, "1")).unwrap().name, cut(&picture(10, "2")).unwrap().name);
    }

    #[test]
    fn what_is_no_piece_is_refused() {
        let good = Segment { hash: vec![0; 32], length: 9, index: 0, count: 1, parity_count: None, is_parity: false, payload: vec![1] };
        let read = |s: Segment| Piece::read(&s.encode_to_vec()).is_some();
        assert!(read(good.clone()));
        assert!(!read(Segment { hash: vec![0; 31], ..good.clone() }));
        assert!(!read(Segment { count: 0, ..good.clone() }));
        assert!(!read(Segment { index: 1, ..good.clone() }));
        assert!(!read(Segment { count: 257, ..good.clone() }));
        assert!(!read(Segment { count: u32::MAX, parity_count: Some(u32::MAX), ..good.clone() }));
        assert!(!read(Segment { is_parity: true, ..good.clone() }));
        assert!(!read(Segment { length: u32::MAX, ..good }));
        assert!(Piece::read(b"hello").is_none());
    }

    #[test]
    fn a_large_picture_is_shrunk_and_a_small_one_left_alone() {
        let noisy = image::RgbaImage::from_fn(1600, 900, |x, y| {
            let n = (x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761) >> 24;
            image::Rgba([n as u8, (x / 7) as u8, (y / 4) as u8, 255])
        });
        let mut png = std::io::Cursor::new(Vec::new());
        noisy.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let data = BASE64_STANDARD.encode(png.into_inner());
        let small = shrink(NewImage { name: "a.b.png".into(), mime: "image/png".into(), width: 1600, height: 900, data }).unwrap();
        let file = BASE64_STANDARD.decode(&small.data).unwrap();
        assert!(file.len() <= MAX_FILE);
        let shown = image::load_from_memory(&file).unwrap();
        assert_eq!((shown.width(), shown.height(), small.name.as_str()), (small.width, small.height, "a.b.jpg"));
        assert!((f64::from(small.width) / f64::from(small.height) - 16.0 / 9.0).abs() < 0.02);
        assert_eq!(shrink(small.clone()), Ok(small));
        let bad =
            NewImage { name: String::new(), mime: String::new(), width: 0, height: 0, data: BASE64_STANDARD.encode(vec![7; MAX_FILE + 1]) };
        assert!(shrink(bad).is_err());
    }
}
