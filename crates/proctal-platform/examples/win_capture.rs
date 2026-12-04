//! Captures the display under the pointer and writes win_capture.jpg to the cwd.
#[cfg(windows)]
fn main() {
    let p = proctal_platform::platform();
    match futures::executor::block_on(p.capture.capture_display_under_pointer()) {
        Ok(a) => {
            println!("{}x{} {} bytes", a.width, a.height, a.jpeg.len());
            let _ = std::fs::write("win_capture.jpg", &a.jpeg);
        }
        Err(e) => println!("failed: {e}"),
    }
}
#[cfg(not(windows))]
fn main() {}
