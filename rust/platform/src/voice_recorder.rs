//! Records the default microphone into a WAV file (Native/VoiceRecorder.cs: Windows' waveIn API), on its own thread.

use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Media::Audio::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::Foundation::WAIT_OBJECT_0;

use crate::single_instance::Handle;

// Core's WaveFile: 16 kHz mono 16-bit (plays everywhere, about 2 MB a minute).
const SAMPLE_RATE: u32 = 16000;
const BYTES_PER_SECOND: u32 = SAMPLE_RATE * 2;

const BUFFERS: usize = 6;
const BUFFER_BYTES: usize = BYTES_PER_SECOND as usize / 20; // 50 ms each
const HEADER_DONE: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum RecordError {
    NoMicrophone,
    MicrophoneStopped,
    /// Disk full, folder not writable, a waveIn error: the text is Windows' own.
    Other(String),
}

impl RecordError {
    /// The English text for Ui.T; None when the message is Windows' own (`to_string`).
    pub fn key(&self) -> Option<&'static str> {
        match self {
            Self::NoMicrophone => Some("no microphone can be used. Plug one in, or allow desktop apps in Windows Settings → Privacy → Microphone."),
            Self::MicrophoneStopped => Some("the microphone stopped."),
            Self::Other(_) => None,
        }
    }
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Other(text) => text,
            _ => self.key().unwrap_or_default(),
        })
    }
}

impl From<io::Error> for RecordError {
    fn from(e: io::Error) -> Self {
        Self::Other(e.to_string())
    }
}

pub struct VoiceRecorder {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct Shared {
    ready: Handle, // set by Windows when a buffer is full, and by stop()
    stop: AtomicBool,
    level: AtomicU64, // an f64's bits
    bytes: AtomicU32,
    failed: Mutex<Option<RecordError>>,
}

impl VoiceRecorder {
    /// Starts recording into a new file.
    pub fn start(path: &Path) -> Result<VoiceRecorder, RecordError> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: BYTES_PER_SECOND,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let ready = Handle(unsafe { CreateEventW(None, false, false, None) }.map_err(io::Error::from)?);
        let mut device = HWAVEIN::default();
        if unsafe { waveInOpen(Some(&mut device), WAVE_MAPPER, &format, Some(ready.0 .0 as usize), None, CALLBACK_EVENT) } != 0 {
            return Err(RecordError::NoMicrophone);
        }
        let microphone = Microphone(device);
        let file = WavWriter::create(path)?; // a failure closes the microphone again
        let shared = Arc::new(Shared { ready, stop: false.into(), level: 0.into(), bytes: 0.into(), failed: Mutex::new(None) });
        let recording = shared.clone();
        let thread = std::thread::Builder::new().name("Voice recording".into()).spawn(move || record(microphone, file, &recording))?;
        Ok(VoiceRecorder { shared, thread: Some(thread) })
    }

    /// How loud it is right now, 0 to 1 (for the moving bars).
    pub fn level(&self) -> f64 {
        f64::from_bits(self.shared.level.load(Ordering::Relaxed))
    }

    pub fn length(&self) -> Duration {
        Duration::from_secs_f64(self.shared.bytes.load(Ordering::Relaxed) as f64 / BYTES_PER_SECOND as f64)
    }

    /// Why recording ended by itself (disk full, microphone unplugged), or None while all is well.
    pub fn failed(&self) -> Option<RecordError> {
        self.shared.failed.lock().unwrap().clone()
    }

    /// Stops and finishes the file (dropping the recorder does the same).
    pub fn stop(self) {}

    /// Stops, drains the last buffer and reports the finalized duration and any write failure.
    pub fn finish(mut self) -> (Duration, Option<RecordError>) {
        self.join();
        (self.length(), self.failed())
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        self.join();
    }
}

impl VoiceRecorder {
    fn join(&mut self) {
        let Some(thread) = self.thread.take() else { return };
        self.shared.stop.store(true, Ordering::Relaxed);
        unsafe {
            let _ = SetEvent(self.shared.ready.0);
        }
        let _ = thread.join();
    }
}

/// An open waveIn device; used by the recording thread only.
struct Microphone(HWAVEIN);
unsafe impl Send for Microphone {}

impl Drop for Microphone {
    fn drop(&mut self) {
        unsafe { waveInClose(self.0) };
    }
}

fn record(microphone: Microphone, mut file: WavWriter, shared: &Shared) {
    const SIZE: u32 = size_of::<WAVEHDR>() as u32;
    let device = microphone.0;
    let mut sound = vec![[0u8; BUFFER_BYTES]; BUFFERS];
    let mut headers = [WAVEHDR::default(); BUFFERS];
    let first = headers.as_mut_ptr(); // Windows writes through it too, so it is the only way to them from here
    for (i, buffer) in sound.iter_mut().enumerate() {
        unsafe {
            let header = first.add(i);
            (*header).lpData = windows::core::PSTR(buffer.as_mut_ptr());
            (*header).dwBufferLength = BUFFER_BYTES as u32;
            waveInPrepareHeader(device, header, SIZE);
            waveInAddBuffer(device, header, SIZE);
        }
    }
    let mut run = || -> Result<(), RecordError> {
        let error = unsafe { waveInStart(device) };
        if error != 0 {
            return Err(RecordError::Other(format!("waveIn error {error}")));
        }
        let (mut next, mut idle, mut stopping) = (0, 0, false);
        loop {
            if shared.stop.load(Ordering::Relaxed) && !stopping {
                unsafe { waveInReset(device) }; // microphone off at once; hands back what is in the buffer being filled
                stopping = true;
                idle = 0;
            }
            let header = unsafe { first.add(next) };
            let flags = unsafe { std::ptr::addr_of!((*header).dwFlags) };
            if unsafe { flags.read_volatile() } & HEADER_DONE == 0 {
                if stopping {
                    return Ok(()); // everything recorded has been written
                }
                if unsafe { WaitForSingleObject(shared.ready.0, 500) } == WAIT_OBJECT_0 {
                    idle = 0;
                } else {
                    idle += 1;
                    if idle >= 6 {
                        return Err(RecordError::MicrophoneStopped);
                    }
                }
                continue;
            }
            let heard = unsafe { std::slice::from_raw_parts((*header).lpData.0, (*header).dwBytesRecorded as usize) };
            if heard.is_empty() && stopping {
                return Ok(());
            }
            file.add(heard)?;
            shared.level.store(peak(heard).to_bits(), Ordering::Relaxed);
            shared.bytes.store(file.bytes, Ordering::Relaxed);
            unsafe { (*header).dwFlags &= !HEADER_DONE };
            if !stopping {
                unsafe { waveInAddBuffer(device, header, SIZE) };
            } else {
                idle += 1;
                if idle > BUFFERS {
                    return Ok(());
                }
            }
            next = (next + 1) % BUFFERS;
        }
    };
    let mut outcome = run();
    unsafe {
        waveInReset(device);
        for i in 0..BUFFERS {
            waveInUnprepareHeader(device, first.add(i), SIZE);
        }
    }
    drop(microphone); // before the buffers it was writing to
    if let Err(e) = file.finish() {
        outcome = Err(e.into());
    }
    if let Err(e) = outcome {
        *shared.failed.lock().unwrap() = Some(e);
    }
}

/// The WAV file being written: its header gets the real size at the end.
struct WavWriter {
    file: File,
    bytes: u32,
}

impl WavWriter {
    fn create(path: &Path) -> io::Result<WavWriter> {
        let mut file = File::options().write(true).create_new(true).open(path)?;
        file.write_all(&header(0))?;
        Ok(WavWriter { file, bytes: 0 })
    }

    fn add(&mut self, sound: &[u8]) -> io::Result<()> {
        self.file.write_all(sound)?;
        self.bytes += sound.len() as u32;
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header(self.bytes))?;
        self.file.sync_all()
    }
}

/// The 44-byte header for `data_bytes` bytes of samples (Core's WaveFile.Header).
fn header(data_bytes: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend(b"RIFF");
    h.extend((36 + data_bytes).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    h.extend(1u16.to_le_bytes()); // PCM
    h.extend(1u16.to_le_bytes()); // mono
    h.extend(SAMPLE_RATE.to_le_bytes());
    h.extend(BYTES_PER_SECOND.to_le_bytes());
    h.extend(2u16.to_le_bytes());
    h.extend(16u16.to_le_bytes());
    h.extend(b"data");
    h.extend(data_bytes.to_le_bytes());
    h
}

/// The loudest sample in a block of 16-bit samples, 0 to 1 (Core's WaveFile.Peak).
fn peak(samples: &[u8]) -> f64 {
    let max = samples.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs()).max().unwrap_or(0);
    max as f64 / 32768.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_a_wav_of_what_came_in() {
        let dir = crate::win32::temp_dir("wav");
        let path = dir.join("a.wav");
        // A fake microphone: three blocks of a ramp, and an empty one as at the end.
        let mut file = WavWriter::create(&path).unwrap();
        let mut sound = Vec::new();
        for block in 0..3i16 {
            let samples: Vec<u8> = (0..800i16).flat_map(|i| (block * 1000 + i).to_le_bytes()).collect();
            file.add(&samples).unwrap();
            sound.extend(samples);
        }
        file.add(&[]).unwrap();
        file.finish().unwrap();
        let written = std::fs::read(&path).unwrap();
        assert_eq!(written[..44], header(sound.len() as u32)[..]);
        assert_eq!(written[4..8], (written.len() as u32 - 8).to_le_bytes());
        assert_eq!(written[44..], sound[..]);
        assert!(WavWriter::create(&path).is_err(), "never over an existing file");
        // Windows reads the length we meant: 2400 samples at 16 kHz.
        assert_eq!(crate::shell_media::length(&path), Duration::from_millis(150));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn peaks() {
        let bytes = |v: &[i16]| v.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>();
        assert_eq!(peak(&bytes(&[0, 100, -16384, 5])), 0.5);
        assert_eq!(peak(&bytes(&[i16::MIN])), 1.0);
        assert_eq!(peak(&[]), 0.0);
    }

    /// Opens the microphone for under a second, so it only runs when asked for: `cargo test -- --ignored microphone`.
    #[test]
    #[ignore]
    fn the_microphone_for_a_moment() {
        let dir = crate::win32::temp_dir("mic");
        let path = dir.join("m.wav");
        match VoiceRecorder::start(&path) {
            Err(e) => println!("no microphone: {e}"),
            Ok(recorder) => {
                std::thread::sleep(Duration::from_millis(400));
                let (length, failed) = (recorder.length(), recorder.failed());
                recorder.stop();
                let size = std::fs::metadata(&path).unwrap().len();
                println!("{length:?} {failed:?} {size} bytes");
                assert!(failed.is_none() && length > Duration::from_millis(100) && size >= 44 + 3200);
                assert_eq!(std::fs::read(&path).unwrap()[..44], header(size as u32 - 44)[..]);
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
