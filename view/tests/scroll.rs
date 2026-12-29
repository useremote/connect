//! What scrolling Settings costs. `cargo test --release --test scroll -- --ignored --nocapture` prints the times.

mod fixtures;
use fixtures::Harness;
use remote_host_view::Msg;
use remote_ui::kumo_native::tiny_skia::Pixmap;
use remote_ui::kumo_native::ui::Input;
use std::time::Instant;

fn settings(scale: f32) -> (Harness, Pixmap) {
    let mut h = Harness::new("settings+admin");
    h.send(Msg::Advanced);
    h.ui.resize((960.0, 680.0), scale);
    let mut pm = Pixmap::new((960.0 * scale) as u32, (680.0 * scale) as u32).unwrap();
    h.ui.render(&mut pm);
    h.ui.input(Input::Move(480.0, 400.0));
    h.ui.render_if_changed(&mut pm);
    (h, pm)
}

#[test]
#[ignore = "timing"]
fn scroll_time() {
    for scale in [1.0, 1.5, 2.0] {
        let (mut h, mut pm) = settings(scale);
        let mut worst = 0.0f64;
        let mut n = 0;
        let start = Instant::now();
        for y in (0..900).step_by(9).chain((0..900).step_by(9).rev()) {
            h.ui.scroll_to("main-settings", y as f32);
            let t = Instant::now();
            h.ui.render_if_changed(&mut pm);
            worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
            n += 1;
        }
        println!("scale {scale}: {:.2} ms a frame, worst {worst:.2} ms, {} pixels", start.elapsed().as_secs_f64() * 1000.0 / n as f64, h.ui.take_painted_pixels() / n);
        let t = Instant::now();
        for _ in 0..50 { h.ui.prepare(); h.ui.scroll_to("main-settings", 1.0); h.ui.prepare(); h.ui.scroll_to("main-settings", 0.0); }
        println!("  layout alone {:.2} ms", t.elapsed().as_secs_f64() * 10.0);
    }
}

/// Scrolling moves what was drawn and paints only the rest: the same pixels as a full paint, for a fraction of it.
#[test]
fn scrolling_matches_a_full_paint_and_costs_a_part_of_one() {
    for scale in [1.0, 1.25, 1.5] {
        let (mut h, mut kept) = settings(scale);
        let window = kept.width() as u64 * kept.height() as u64;
        // On average: what one step costs depends on which rows the edges cut.
        let (steps, mut costs) = ([7.0, 40.0, 41.5], 0);
        for y in [7.0, 40.0, 41.5, 160.0, 120.0, 0.0, 5000.0, 4990.0, 300.0] {
            h.ui.scroll_to("main-settings", y);
            h.ui.take_painted_pixels();
            h.ui.render_if_changed(&mut kept);
            let cost = h.ui.take_painted_pixels();
            if steps.contains(&y) { costs += cost; }
            let shown = kept.clone();
            h.ui.render(&mut kept);
            // Curves cut by the strip's edge round a little differently: a few text and corner pixels, by a shade nobody sees.
            let off: Vec<u8> = shown.data().iter().zip(kept.data()).map(|(a, b)| a.abs_diff(*b)).filter(|d| *d > 2).collect();
            assert!(off.len() < 100 && off.iter().all(|d| *d <= 10), "{y} at {scale}: {off:?}");
        }
        let average = costs / steps.len() as u64;
        assert!(average < window * 7 / 10, "at {scale}: {average} of {window} pixels");
    }
}
