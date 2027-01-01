//! The microphone and the speakers. Basecamp lets no app near either, so the hub works them, for its UI only.
//!
//! It speaks PulseAudio's protocol, which PipeWire answers too, so no library of the system is needed. One recording and
//! one playback at a time, each in a thread that ends with it.

use crate::voice::{self, RATE};
use futures::executor::block_on;
use hurdling_cats_interface::contract::{Code, Error, Result};
use hurdling_cats_interface::hub::{Playing, Recording, Sound};
use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{self, ChannelMap, PlaybackStreamParams, RecordStreamParams, SampleFormat, SampleSpec};
use pulseaudio::{AsPlaybackSource, Client, ClientError};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A recording ends if nobody has asked how it goes for this long: the page that shows it is gone.
const ALONE: Duration = Duration::from_secs(4);
/// How much sound is passed at a time. Short, for the level to move and for "stop" to be at once.
const STEP: Duration = Duration::from_millis(100);

/// In bytes, for all servers.
const COOKIE: usize = 256;

const SPEC: SampleSpec = SampleSpec { format: SampleFormat::S16Le, channels: 1, sample_rate: RATE as u32 };

fn bytes(time: Duration) -> u32 {
    (time.as_millis() as usize * RATE / 1000 * 2) as u32
}

fn ms(samples: usize) -> u32 {
    (samples * 1000 / RATE) as u32
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failed(e: ClientError) -> Error {
    match e {
        ClientError::ServerUnavailable | ClientError::Io(_) => {
            Error::new(Code::Unavailable, "no sound system was found: PipeWire or PulseAudio has to run")
        }
        e => Error::new(Code::Failed, format!("the sound system refused: {e}")),
    }
}

fn connect() -> Result<Client> {
    let at = pulseaudio::socket_path_from_env().ok_or_else(|| failed(ClientError::ServerUnavailable))?;
    let socket = UnixStream::connect(at).map_err(|e| failed(e.into()))?;
    // Programs of the same person get in without the cookie, which is only there if libpulse was used once. PipeWire still
    // wants something of its size.
    let cookie = pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok()).filter(|c| c.len() == COOKIE);
    Client::new_unix(c"Hurdling Cats", socket, Some(cookie.unwrap_or_else(|| vec![0; COOKIE]))).map_err(failed)
}

/// What the thread that records has heard so far.
struct Heard {
    speech: Vec<i16>,
    /// How many samples there is room for.
    room: usize,
    /// Of the last step, in percent of the loudest.
    level: u8,
    asked: Instant,
}

struct Recorder {
    heard: Arc<Mutex<Heard>>,
    /// Dropped to end it.
    stop: Sender<()>,
    thread: JoinHandle<()>,
}

struct Player {
    at: Arc<Mutex<usize>>,
    speech: usize,
    /// Told to end it, by whichever comes first: us, or the last sound.
    stop: Sender<()>,
    thread: JoinHandle<()>,
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

#[derive(Default)]
pub struct Sounds {
    recorder: Mutex<Option<Recorder>>,
    player: Mutex<Option<Player>>,
}

impl Sounds {
    /// Starts to record what fits in a file of so many bytes. Ends what plays and what was recorded before.
    pub fn record(&self, most: usize) -> Result<()> {
        let room = voice::room(most);
        if room == 0 {
            return Err(Error::new(Code::NotPossible, "no recordings can be sent here"));
        }
        self.stop();
        let mut recorder = lock(&self.recorder);
        drop(recorder.take());
        let client = connect()?;
        let source = block_on(client.source_info_by_name(protocol::DEFAULT_SOURCE.to_owned()));
        // Without a microphone, the default is what the speakers play.
        let Ok(source) = source.map(|s| (s.index, s.monitor_of_sink_index)) else { return Err(no_microphone()) };
        if source.1.is_some() {
            return Err(no_microphone());
        }
        let heard = Arc::new(Mutex::new(Heard { speech: Vec::new(), room, level: 0, asked: Instant::now() }));
        let params = RecordStreamParams {
            sample_spec: SPEC,
            channel_map: ChannelMap::mono(),
            source_index: Some(source.0),
            buffer_attr: BufferAttr { fragment_size: bytes(STEP), ..Default::default() },
            flags: StreamFlags { adjust_latency: true, ..Default::default() },
            ..Default::default()
        };
        let hears = heard.clone();
        let stream = block_on(client.create_record_stream(params, move |data: &[u8]| lock(&hears).add(data))).map_err(failed)?;
        let (stop, stopped) = channel::<()>();
        let hears = heard.clone();
        let thread = std::thread::spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(STEP) {
                let mut heard = lock(&hears);
                if heard.asked.elapsed() > ALONE {
                    heard.speech = Vec::new();
                    heard.room = 0;
                }
                if heard.full() {
                    break;
                }
            }
            // The microphone is free again from here on.
            let _ = block_on(stream.delete());
            drop(client);
        });
        *recorder = Some(Recorder { heard, stop, thread });
        Ok(())
    }

    /// Ends the recording. Answers what was said, in a file no larger than was asked for.
    pub fn recorded(&self, most: usize) -> Result<(Vec<u8>, u32)> {
        let Some(recorder) = lock(&self.recorder).take() else { return Err(Error::new(Code::NotFound, "nothing is being recorded")) };
        drop(recorder.stop);
        let _ = recorder.thread.join();
        let speech = std::mem::take(&mut lock(&recorder.heard).speech);
        if speech.is_empty() {
            return Err(Error::new(Code::Failed, "nothing came from the microphone"));
        }
        Ok((voice::encode(&speech, most)?, ms(speech.len())))
    }

    /// Ends the recording and forgets it.
    pub fn discard(&self) {
        drop(lock(&self.recorder).take());
    }

    /// Ends what plays.
    pub fn stop(&self) {
        drop(lock(&self.player).take());
    }

    /// Plays a recording from its start, in place of what plays.
    pub fn play(&self, file: &[u8]) -> Result<()> {
        let speech = voice::decode(file)?;
        let mut player = lock(&self.player);
        drop(player.take());
        let client = connect()?;
        let params = PlaybackStreamParams {
            sample_spec: SPEC,
            channel_map: ChannelMap::mono(),
            sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
            buffer_attr: BufferAttr { target_length: bytes(2 * STEP), minimum_request_length: bytes(STEP / 2), ..Default::default() },
            ..Default::default()
        };
        let at = Arc::new(Mutex::new(0));
        let (length, next) = (speech.len(), at.clone());
        let source = move |room: &mut [u8]| {
            let mut at = lock(&next);
            let part = &speech[*at..speech.len().min(*at + room.len() / 2)];
            room.as_chunks_mut().0.iter_mut().zip(part).for_each(|(to, s)| *to = s.to_le_bytes());
            *at += part.len();
            part.len() * 2
        };
        let stream = block_on(client.create_playback_stream(params, source.as_playback_source())).map_err(failed)?;
        let (stop, stopped) = channel::<()>();
        let (end, ended) = (stream.clone(), stop.clone());
        // Waits for the last sound to be out. It ends with the connection if that never comes.
        std::thread::spawn(move || {
            let _ = block_on(end.play_all());
            let _ = ended.send(());
        });
        let thread = std::thread::spawn(move || {
            let _ = stopped.recv();
            let _ = block_on(stream.delete());
            drop(client);
        });
        *player = Some(Player { at, speech: length, stop, thread });
        Ok(())
    }

    pub fn now(&self) -> Sound {
        let recording = lock(&self.recorder).as_ref().and_then(|r| {
            let mut heard = lock(&r.heard);
            heard.asked = Instant::now();
            // Not one that was given up.
            (heard.room > 0).then(|| Recording {
                ms: ms(heard.speech.len()),
                most_ms: ms(heard.room),
                level: heard.level,
                full: heard.full(),
            })
        });
        let player = lock(&self.player);
        let playing = player.as_ref().filter(|p| !p.thread.is_finished()).map(|p| Playing { ms: ms(*lock(&p.at)), of_ms: ms(p.speech) });
        Sound { recording, playing }
    }
}

fn no_microphone() -> Error {
    Error::new(Code::NotPossible, "no microphone was found")
}

impl Heard {
    fn add(&mut self, data: &[u8]) {
        let new = data.as_chunks().0.iter().map(|s| i16::from_le_bytes(*s));
        let loudest = new.clone().map(i16::unsigned_abs).max().unwrap_or(0);
        self.level = (u32::from(loudest) * 100 / 32_768) as u8;
        let room = self.room.saturating_sub(self.speech.len());
        self.speech.extend(new.take(room));
    }

    fn full(&self) -> bool {
        self.speech.len() >= self.room
    }
}
