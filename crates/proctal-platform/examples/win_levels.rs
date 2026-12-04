//! Prints interviewer (loopback) and candidate (mic) levels for 5 seconds.
#[cfg(windows)]
fn main() {
    use futures::StreamExt;
    use proctal_core::contracts::Speaker;
    use std::time::{Duration, Instant};

    let p = proctal_platform::platform();
    for sp in [Speaker::Interviewer, Speaker::Candidate] {
        match p.audio.list_devices(sp) {
            Ok(d) => println!("{sp:?} devices: {d:?}"),
            Err(e) => println!("{sp:?} list failed: {e}"),
        }
    }
    println!(
        "bad id -> {:?}",
        futures::executor::block_on(p.audio.open(Speaker::Interviewer, Some("nope".into()))).err()
    );
    let mut handles = Vec::new();
    for sp in [Speaker::Interviewer, Speaker::Candidate] {
        let audio = p.audio.clone();
        handles.push(std::thread::spawn(move || {
            let mut s = match futures::executor::block_on(audio.open(sp, None)) {
                Ok(s) => s,
                Err(e) => return println!("{sp:?}: open failed: {e}"),
            };
            let (mut n, mut max, mut bad) = (0u32, 0f32, 0u32);
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end {
                match futures::executor::block_on(s.next()) {
                    Some(f) => {
                        n += 1;
                        max = max.max(f.rms);
                        if f.pcm16.len() != 4800 {
                            bad += 1;
                        }
                        if n % 10 == 0 {
                            println!("{sp:?} frame {n} rms {:.4}", f.rms);
                        }
                    }
                    None => return println!("{sp:?}: stream ended after {n} frames"),
                }
            }
            println!("{sp:?}: {n} frames in 5 s, max rms {max:.4}, wrong-size frames {bad}");
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    println!(
        "mic permission: {:?}",
        p.permissions
            .status(proctal_core::contracts::Permission::Microphone)
    );
    println!(
        "reduce transparency: {}",
        p.appearance.reduce_transparency()
    );
}
#[cfg(not(windows))]
fn main() {}
