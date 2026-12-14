//! Alone in its file: it needs a process in which no other thread has started COM.

use opennote_ui::gfx::{decode, Pixels};

#[test]
fn pictures_decode_after_the_first_thread_that_did_has_ended() {
    let png = std::thread::spawn(|| Pixels { w: 2, h: 2, data: vec![255; 16] }.to_png().unwrap()).join().unwrap();
    for _ in 0..20 {
        let png = png.clone();
        let picture = std::thread::spawn(move || decode(&png, 0).unwrap()).join().unwrap();
        assert_eq!((picture.w, picture.h), (2, 2));
    }
}
