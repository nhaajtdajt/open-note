//! Reads text aloud with the voices installed in Windows (SAPI), fully offline (Services/SpeechService.cs).
//! The speech engine is created when you start reading and released as soon as it is done, so it
//! costs nothing the rest of the time.

use windows::core::{Result, BSTR};
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

const MAX_CHARS: usize = 1500;

/// Why nothing is read. `key` is the English text for Ui.T.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechProblem {
    NothingToRead,
    Unavailable,
    /// {0} in its text is the language's name.
    NoVoice,
    Failed,
}

impl SpeechProblem {
    pub fn key(self) -> &'static str {
        match self {
            Self::NothingToRead => "There is nothing to read.",
            Self::Unavailable => "Windows speech isn't available on this PC.",
            Self::NoVoice => "No {0} voice is installed. Add one in Settings → Time & language → Speech.",
            Self::Failed => "Couldn't read this text aloud.",
        }
    }
}

/// Belongs to the UI thread (which has COM).
#[derive(Default)]
pub struct Speech {
    voice: Option<ISpeechVoice>,
}

impl Speech {
    pub fn is_speaking(&self) -> bool {
        self.voice.is_some()
    }

    /// Starts reading `text` with a voice for `voice_id` (Language.VoiceId, a primary language id).
    /// While it speaks, call `poll` every 250 ms.
    pub fn speak(&mut self, text: &str, voice_id: i32) -> std::result::Result<(), SpeechProblem> {
        self.stop();
        let text: Vec<u16> = text.trim().encode_utf16().take(MAX_CHARS).collect();
        if text.is_empty() {
            return Err(SpeechProblem::NothingToRead);
        }
        let voice: ISpeechVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }.map_err(|_| SpeechProblem::Unavailable)?;
        let chosen = find_voice(&voice, voice_id).map_err(|_| SpeechProblem::Failed)?.ok_or(SpeechProblem::NoVoice)?;
        self.voice = Some(voice.clone()); // so stop() releases it if speaking fails
        let started = unsafe {
            voice
                .putref_Voice(&chosen)
                .and_then(|_| voice.Speak(&BSTR::from_wide(&text), SpeechVoiceSpeakFlags(SVSFlagsAsync.0 | SVSFPurgeBeforeSpeak.0)))
        };
        if started.is_err() {
            self.stop();
            return Err(SpeechProblem::Failed);
        }
        Ok(())
    }

    /// Stops reading and frees the speech engine. (C# also trims memory 3 s later: the app's job.)
    pub fn stop(&mut self) {
        if let Some(voice) = self.voice.take() {
            unsafe {
                let _ = voice.Speak(&BSTR::new(), SVSFPurgeBeforeSpeak); // cut off whatever is being read
            }
        }
    }

    /// Frees the engine once everything has been read; whether it still speaks.
    pub fn poll(&mut self) -> bool {
        let Some(voice) = &self.voice else { return false };
        // An unreadable state counts as finished.
        if unsafe { voice.Status().and_then(|s| s.RunningState()) }.map_or(true, |state| state == SRSEDone) {
            self.stop();
        }
        self.is_speaking()
    }
}

impl Drop for Speech {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The first installed voice whose primary language is `language`.
fn find_voice(voice: &ISpeechVoice, language: i32) -> Result<Option<ISpeechObjectToken>> {
    unsafe {
        let voices = voice.GetVoices(&BSTR::new(), &BSTR::new())?;
        for i in 0..voices.Count()? {
            let candidate = voices.Item(i)?;
            let lang = candidate.GetAttribute(&BSTR::from("Language"))?.to_string();
            if primary_language(&lang) == Some(language) {
                return Ok(Some(candidate));
            }
        }
        Ok(None)
    }
}

/// "409" or "409;9": the language id of the voice in hex.
fn primary_language(attribute: &str) -> Option<i32> {
    i32::from_str_radix(attribute.split(';').next()?.trim(), 16).ok().map(|id| id & 0x3FF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::Com;

    #[test]
    fn voice_languages() {
        assert_eq!(primary_language("409;9"), Some(0x09));
        assert_eq!(primary_language("42A"), Some(0x2A));
        assert_eq!(primary_language(""), None);
    }

    #[test]
    fn problems_and_an_empty_text() {
        let _com = Com::new();
        let mut speech = Speech::default();
        assert_eq!(speech.speak(" \n", 0x09), Err(SpeechProblem::NothingToRead));
        assert_eq!(speech.speak("x", 0x3FF), Err(SpeechProblem::NoVoice)); // no such language
        assert!(!speech.is_speaking() && !speech.poll());
    }

    /// The whole path with an English voice, into a silent output instead of the speakers.
    #[test]
    fn reads_to_the_end_and_stops() {
        let _com = Com::new();
        let voice: ISpeechVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }.unwrap();
        let Some(english) = find_voice(&voice, 0x09).unwrap() else { return };
        unsafe {
            let memory: ISpeechMemoryStream = CoCreateInstance(&SpMemoryStream, None, CLSCTX_ALL).unwrap();
            voice.putref_AudioOutputStream(&memory).unwrap();
            voice.putref_Voice(&english).unwrap();
            voice.Speak(&BSTR::from("one two three"), SVSFlagsAsync).unwrap();
            let mut speech = Speech { voice: Some(voice.clone()) };
            assert!(crate::win32::pump_until(|| !speech.poll(), std::time::Duration::from_secs(10)));
            voice.Speak(&BSTR::from("one two three four five six seven eight"), SVSFlagsAsync).unwrap();
            speech.voice = Some(voice);
            speech.stop();
            assert!(!speech.is_speaking());
        }
    }
}
