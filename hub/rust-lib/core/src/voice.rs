//! Voice messages as files: speech in Opus, in an Ogg file (RFC 7845), which other players open too.

use hurdling_cats_interface::contract::{Code, Error, Result};
use ogg::{PacketReader, PacketWriteEndInfo, PacketWriter};
use ropus::{Application, Bitrate, Channels, DecodeMode, Decoder, Encoder, FrameDuration, Signal};
use std::io::Cursor;

/// Samples in a second, on one channel. Speech has little above half of it.
pub const RATE: usize = 16_000;
/// Long packets cost less at the few bits that there are.
const FRAME: usize = RATE * 60 / 1000;
/// Ogg Opus counts in 48 kHz, whatever was recorded.
const TICKS: usize = 48_000 / RATE;
const PACKETS_IN_PAGE: usize = 50;
/// Bits in a second. More is hardly heard in speech, and with less it gets hard to understand.
const BEST: usize = 16_000;
const WORST: usize = 6_000;
/// What Ogg adds in a second, and once.
const OGG: usize = 30;
const HEADERS: usize = 200;
/// Longer ones are cut off here: a small file can claim to hold hours.
const LONGEST: usize = 10 * 60 * RATE;

/// How many samples of speech fit in a file of so many bytes.
pub fn room(bytes: usize) -> usize {
    (bytes.saturating_sub(HEADERS) / (WORST / 8 + OGG) * RATE).min(LONGEST)
}

pub fn encode(speech: &[i16], most: usize) -> Result<Vec<u8>> {
    let seconds = speech.len().div_ceil(RATE).max(1);
    let mut bits = ((most.saturating_sub(HEADERS) / seconds).saturating_sub(OGG) * 8).clamp(WORST, BEST);
    loop {
        let file = encode_at(speech, bits as u32).map_err(|e| Error::new(Code::Failed, format!("can't write the recording: {e}")))?;
        if file.len() <= most {
            return Ok(file);
        }
        // What was asked of the encoder is an average that it can miss.
        bits = bits * 9 / 10;
        if bits < WORST / 2 {
            return Err(Error::new(Code::Invalid, "the recording is too long"));
        }
    }
}

fn encode_at(speech: &[i16], bits: u32) -> std::result::Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut encoder = Encoder::builder(RATE as u32, Channels::Mono, Application::Voip)
        .bitrate(Bitrate::Bits(bits))
        .signal(Signal::Voice)
        .frame_duration(FrameDuration::Ms60)
        .build()?;
    let skip = encoder.lookahead() as usize;
    let mut out = PacketWriter::new(Vec::new());
    let serial = 1;
    let mut head = b"OpusHead\x01\x01".to_vec();
    head.extend(((skip * TICKS) as u16).to_le_bytes());
    head.extend((RATE as u32).to_le_bytes());
    head.extend([0, 0, 0]);
    out.write_packet(head, serial, PacketWriteEndInfo::EndPage, 0)?;
    // No program and no tags: nothing about who recorded it.
    out.write_packet(b"OpusTags\0\0\0\0\0\0\0\0".to_vec(), serial, PacketWriteEndInfo::EndPage, 0)?;
    // The end of the speech comes out of the encoder late by what it looks ahead.
    let packets = (speech.len() + skip).div_ceil(FRAME).max(1);
    let mut packet = [0u8; 1500];
    for n in 0..packets {
        let mut frame = [0i16; FRAME];
        let part = speech.get(n * FRAME..).unwrap_or_default();
        let held = part.len().min(FRAME);
        frame[..held].copy_from_slice(&part[..held]);
        let size = encoder.encode(&frame, &mut packet)?;
        let (end, at) = match n + 1 {
            last if last == packets => (PacketWriteEndInfo::EndStream, speech.len() + skip),
            n if n % PACKETS_IN_PAGE == 0 => (PacketWriteEndInfo::EndPage, n * FRAME),
            n => (PacketWriteEndInfo::NormalPacket, n * FRAME),
        };
        out.write_packet(packet[..size].to_vec(), serial, end, (at * TICKS) as u64)?;
    }
    Ok(out.into_inner())
}

pub fn decode(file: &[u8]) -> Result<Vec<i16>> {
    let broken = |why: &dyn std::fmt::Display| Error::new(Code::Failed, format!("can't read the recording: {why}"));
    let mut packets = PacketReader::new(Cursor::new(file));
    let head = packets.read_packet().map_err(|e| broken(&e))?.ok_or_else(|| broken(&"it is empty"))?.data;
    if !head.starts_with(b"OpusHead") || head.len() < 19 {
        return Err(Error::new(Code::NotPossible, "only recordings in Ogg Opus can be played here"));
    }
    let skip = u16::from_le_bytes([head[10], head[11]]) as usize / TICKS;
    packets.read_packet().map_err(|e| broken(&e))?;
    // Two channels become one.
    let mut decoder = Decoder::new(RATE as u32, Channels::Mono).map_err(|e| broken(&e))?;
    let mut speech = Vec::new();
    let mut frame = vec![0i16; decoder.max_frame_samples_per_channel()];
    let mut end = None;
    while speech.len() < LONGEST {
        let Some(packet) = packets.read_packet().map_err(|e| broken(&e))? else { break };
        let size = decoder.decode(&packet.data, &mut frame, DecodeMode::Normal).map_err(|e| broken(&e))?;
        speech.extend_from_slice(&frame[..size]);
        if packet.last_in_stream() {
            end = usize::try_from(packet.absgp_page()).ok().map(|ticks| ticks / TICKS);
            break;
        }
    }
    speech.truncate(end.unwrap_or(usize::MAX).min(LONGEST));
    Ok(speech.split_off(skip.min(speech.len())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something like a voice: a low tone with overtones, in syllables.
    fn speech(seconds: f64) -> Vec<i16> {
        (0..(seconds * RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                let tone = |f: f64, a: f64| a * (t * f * std::f64::consts::TAU).sin();
                let syllable = (t * 3.0 * std::f64::consts::TAU).sin().max(0.0);
                ((tone(140.0, 0.5) + tone(560.0, 0.25) + tone(1400.0, 0.12)) * syllable * 20_000.0) as i16
            })
            .collect()
    }

    fn likeness(a: &[i16], b: &[i16]) -> f64 {
        let dot = |a: &[i16], b: &[i16]| a.iter().zip(b).map(|(a, b)| f64::from(*a) * f64::from(*b)).sum::<f64>();
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
    }

    #[test]
    fn what_was_said_comes_back_in_time() {
        for seconds in [0.02, 0.5, 7.3] {
            let said = speech(seconds);
            let heard = decode(&encode(&said, 40 << 10).unwrap()).unwrap();
            assert_eq!(heard.len(), said.len());
            assert!(seconds < 0.1 || likeness(&said, &heard) > 0.8, "{seconds}: {}", likeness(&said, &heard));
        }
        assert_eq!(decode(&encode(&[], 40 << 10).unwrap()).unwrap().len(), 0);
    }

    #[test]
    fn the_longest_recording_fits() {
        let most = 5 << 10;
        let file = encode(&speech(room(most) as f64 / RATE as f64), most).unwrap();
        assert!(file.len() <= most && file.len() > most / 2, "{} of {most}", file.len());
        assert_eq!(room(40 << 10) / RATE, 52);
        assert_eq!(room(100), 0);
        assert!(encode(&speech(6.0), 1 << 10).is_err());
    }

    #[test]
    fn damaged_files_are_an_error_or_noise() {
        let whole = encode(&speech(0.5), 40 << 10).unwrap();
        for at in (0..whole.len()).step_by(7) {
            let _ = decode(&whole[..at]);
            for bit in [0x01, 0x80, 0xff] {
                let mut file = whole.clone();
                file[at] ^= bit;
                let _ = decode(&file);
            }
        }
        assert_eq!(decode(b"").unwrap_err().code, Code::Failed);
        assert_eq!(decode(b"RIFF....WAVEfmt ").unwrap_err().code, Code::Failed);
    }

    #[test]
    fn a_small_file_cannot_claim_hours() {
        let mut out = PacketWriter::new(Vec::new());
        out.write_packet(b"OpusHead\x01\x01\0\0\x80\x3e\0\0\0\0\0".to_vec(), 1, PacketWriteEndInfo::EndPage, 0).unwrap();
        out.write_packet(b"OpusTags".to_vec(), 1, PacketWriteEndInfo::EndPage, 0).unwrap();
        for _ in 0..30_000 {
            // Two frames of 60 ms with nothing in them.
            out.write_packet(vec![0x19], 1, PacketWriteEndInfo::NormalPacket, 0).unwrap();
        }
        assert_eq!(decode(&out.into_inner()).unwrap().len(), LONGEST);
    }
}
