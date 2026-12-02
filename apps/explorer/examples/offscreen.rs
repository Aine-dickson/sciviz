//! Render one frame of an item with **no window**: the host-neutral path (`OffscreenHost::headless`) that a web page, a
//! mobile app or Rux would use with its own device. Takes the Explorer's flags.
//!
//! `cargo run --release -p svf-explorer --example offscreen -- --structure fixtures/items/water-molecules.item.ron --timeline story --at 26 --screenshot out.png`

use std::{fs::File, io::BufWriter, path::Path};

use svf_player::{
    frame::{refresh_overlay, structure_renderer},
    structure_view::{parse_structure_args, StructureScene},
};
use svf_render::{overlay::TextKit, OffscreenHost};

const WIDTH: u32 = 1600;
const HEIGHT: u32 = 1200;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Err(error) = run(&args) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let config = parse_structure_args(args)?.ok_or("usage: offscreen --structure <file> [--timeline <id>] [--at <s>] --screenshot <out.png>")?;
    let out = config.screenshot.clone().ok_or("--screenshot <out.png> is required")?;
    let scene = StructureScene::load(&config)?;
    // The same colour format as the Explorer's window, so the pictures match.
    let host = pollster::block_on(OffscreenHost::headless(WIDTH, HEIGHT, svf_render::wgpu::TextureFormat::Bgra8UnormSrgb))
        .map_err(|e| e.to_string())?;
    let mut renderer = pollster::block_on(structure_renderer(host, &scene)).map_err(|e| e.to_string())?;
    let mut kit = TextKit::new();
    refresh_overlay(&scene, &mut renderer, &mut kit, [WIDTH, HEIGHT]);
    let image = renderer.capture_rgba8(WIDTH, HEIGHT).map_err(|e| e.to_string())?;
    let file = File::create(Path::new(&out)).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&image.rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    eprintln!("wrote {} ({}x{}) with no window", out.display(), image.width, image.height);
    Ok(())
}
