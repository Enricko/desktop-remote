//! Ukur kecepatan capture + encode:
//! `cargo run --release -p desktop-remote-core --example bench_capture`
fn main() -> anyhow::Result<()> {
    use desktop_remote_core::capture::FastCapturer;
    use std::time::Instant;

    let mut cap = FastCapturer::new()?;
    let (w, h) = cap.dimensions();
    println!("layar {w}x{h}, backend capture: {}", cap.backend());

    for out_w in [w as usize, 1920, 1280, 960] {
        cap.set_output_width(out_w);
        let (ow, oh) = cap.output_dimensions();
        for q in [45u8, 70] {
            let n = 20;
            let t = Instant::now();
            let mut bytes = 0;
            for _ in 0..n {
                bytes += cap.capture_delta_packet(q, true)?.map(|p| p.len()).unwrap_or(0);
            }
            let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
            println!(
                "{ow}x{oh} q{q} frame penuh: {ms:5.1} ms (maks {:3.0} FPS), {:4} KB/frame",
                1000.0 / ms,
                bytes / n / 1024
            );
        }
    }

    let n = 50;
    let t = Instant::now();
    for _ in 0..n {
        cap.capture_delta_packet(70, false)?;
    }
    println!(
        "layar diam: {:.2} ms/frame, backend: {}",
        t.elapsed().as_secs_f64() * 1000.0 / n as f64,
        cap.backend()
    );
    Ok(())
}
