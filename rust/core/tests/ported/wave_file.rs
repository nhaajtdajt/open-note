use opennote_core::wave_file::*;
use std::io::{Cursor, ErrorKind};
use std::time::Duration;

fn wav(samples: &[i16], cut_bytes: usize) -> Cursor<Vec<u8>> {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    Cursor::new([&header(data.len() as i32)[..], &data[..data.len() - cut_bytes]].concat())
}

#[test]
fn read_waveform_gives_length_and_bars() {
    let mut samples = vec![0; SAMPLE_RATE * 2];
    samples[SAMPLE_RATE * 2 - 10] = -16384; // loudest, near the end
    samples[10] = 8192;
    assert_eq!(read_waveform(&mut wav(&samples, 0), 4).unwrap(), (Duration::from_secs(2), vec![0.5, 0.0, 0.0, 1.0]));
}

#[test]
fn read_waveform_takes_a_recording_cut_short_and_silence() {
    let length = |wav: &mut Cursor<Vec<u8>>| read_waveform(wav, 8).unwrap().0;
    assert_eq!(length(&mut wav(&vec![0; SAMPLE_RATE], SAMPLE_RATE)), Duration::from_millis(500));
    assert!(read_waveform(&mut wav(&[0; 100], 0), 96).unwrap().1.iter().all(|&b| b == 0.0));
    assert_eq!(length(&mut wav(&[], 0)), Duration::ZERO);
}

#[test]
fn read_waveform_refuses_other_files() {
    for file in [b"hello".to_vec(), header(0)[..36].to_vec()] {
        assert_eq!(read_waveform(&mut Cursor::new(file), 8).unwrap_err().kind(), ErrorKind::InvalidData);
    }
}
