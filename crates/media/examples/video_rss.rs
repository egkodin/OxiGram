use media::{Output, VideoDecoder};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

fn next(decoder: &VideoDecoder) -> Output {
    let start = Instant::now();
    loop {
        if let Some(output) = decoder.poll() {
            return output;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "decoder stalled");
        thread::sleep(Duration::from_millis(5));
    }
}

fn main() {
    let clip = std::env::var_os("OXIGRAM_OFFLINE_CLIP").expect("path to a local 1080p fixture");
    let decoder = VideoDecoder::open(Path::new(&clip), (960, 540)).expect("open 1080p fixture");
    let Output::Info(info) = next(&decoder) else {
        panic!("the info comes first");
    };
    assert_eq!((info.width, info.height), (1920, 1080));
    let mut count = 0;
    let started = Instant::now();
    loop {
        match next(&decoder) {
            Output::Frame(frame) => {
                assert_eq!((frame.width, frame.height), (960, 540));
                assert_eq!(frame.pixels.len(), 960 * 540 * 4);
                thread::sleep(frame.position.saturating_sub(started.elapsed()));
                count += 1;
            }
            Output::End => break,
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(count, 240);
}
