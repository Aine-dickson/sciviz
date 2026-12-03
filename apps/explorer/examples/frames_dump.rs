//! Render N frames of a repeating item across one cycle, headless, as PNG files, and report what each frame cost.
//! A source of real SVF pictures for stress-testing a host's image path (Rux's `<image>`), and of the SVF-side cost
//! of a frame (render, read back, PNG encode).
//!
//! `cargo run --release -p svf-explorer --example frames_dump -- --structure fixtures/items/heartbeat.item.ron --timeline story --out <dir> --count 90 --size 640x400`

use std::{fs::File, io::BufWriter, path::PathBuf, time::Instant};

use svf_player::{
    frame::{refresh_overlay, structure_renderer, upload_structure},
    structure_view::{parse_structure_args, StructureScene},
};
use svf_render::{overlay::TextKit, OffscreenHost};

fn take(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let at = args.iter().position(|a| a == flag)?;
    args.remove(at);
    (at < args.len()).then(|| args.remove(at))
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    if let Err(error) = run(&mut args) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run(args: &mut Vec<String>) -> Result<(), String> {
    let out = PathBuf::from(take(args, "--out").ok_or("--out <dir> is required")?);
    let count: usize = take(args, "--count").map_or(Ok(90), |v| v.parse().map_err(|_| "--count <n>"))?;
    let size = take(args, "--size").unwrap_or_else(|| "640x400".into());
    let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))).ok_or("--size <w>x<h>")?;
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let no_encode = args.iter().position(|a| a == "--no-encode").map(|at| args.remove(at)).is_some();
    let tolerance: Option<f32> = take(args, "--sort-tolerance").map(|v| v.parse().map_err(|_| "--sort-tolerance <fraction>")).transpose()?;
    let scale: Option<f32> = take(args, "--scale").map(|v| v.parse().map_err(|_| "--scale <0.25..1>")).transpose()?;
    let config = parse_structure_args(args)?.ok_or("--structure <file> is required")?;
    let mut scene = StructureScene::load(&config)?;
    let cycle = scene.duration().ok_or("no timeline")?;
    let host = pollster::block_on(OffscreenHost::headless(w, h, svf_render::wgpu::TextureFormat::Bgra8UnormSrgb)).map_err(|e| e.to_string())?;
    let mut renderer = pollster::block_on(structure_renderer(host, &scene)).map_err(|e| e.to_string())?;
    if let Some(scale) = scale {
        renderer.set_render_scale(scale);
    }
    if let Some(fraction) = tolerance {
        renderer.set_sort_tolerance(fraction);
    }
    let mut kit = TextKit::new();
    // Per-stage seconds: scene eval, structure upload, camera, overlay, render+readback.
    let mut stage = [0.0f64; 5];
    let (mut render_s, mut encode_s, mut bytes) = (0.0, 0.0, 0usize);
    for i in 0..count {
        let t = cycle * i as f64 / count as f64;
        let started = Instant::now();
        let mut lap = Instant::now();
        let mut mark = |slot: usize| {
            stage[slot] += lap.elapsed().as_secs_f64();
            lap = Instant::now();
        };
        scene.set_cycle_time(t)?;
        mark(0);
        upload_structure(&scene, &mut renderer).map_err(|e| e.to_string())?;
        mark(1);
        if let Ok(Some(camera)) = scene.timeline_camera() {
            renderer.set_camera(camera).map_err(|e| e.to_string())?;
        }
        mark(2);
        refresh_overlay(&scene, &mut renderer, &mut kit, [w, h]);
        mark(3);
        let image = renderer.capture_rgba8(w, h).map_err(|e| e.to_string())?;
        mark(4);
        render_s += started.elapsed().as_secs_f64();
        if no_encode {
            continue;
        }
        let started = Instant::now();
        let path = out.join(format!("f{i:04}.png"));
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(&path).map_err(|e| e.to_string())?), image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&image.rgba).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        encode_s += started.elapsed().as_secs_f64();
        bytes += std::fs::metadata(&path).map_err(|e| e.to_string())?.len() as usize;
    }
    let n = count as f64;
    eprintln!(
        "stages ms/frame: scene {:.1} | upload {:.1} | camera {:.1} | overlay {:.1} | render+readback {:.1}",
        stage[0] / n * 1000.0, stage[1] / n * 1000.0, stage[2] / n * 1000.0, stage[3] / n * 1000.0, stage[4] / n * 1000.0
    );
    eprintln!(
        "{count} frames of {w}x{h} over a {cycle:.2} s cycle: render+readback {:.1} ms/frame, PNG encode {:.1} ms/frame, {:.0} KB/frame",
        render_s / n * 1000.0,
        encode_s / n * 1000.0,
        bytes as f64 / n / 1024.0
    );
    Ok(())
}
