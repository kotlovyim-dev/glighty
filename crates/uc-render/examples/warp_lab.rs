//! Frame Warp against the truth: draws at one camera angle, warps to another, and compares with
//! a real picture from there. Also times the passes.
//!
//! `cargo run -p uc-render --example warp_lab -- <out_dir> [width height]`

use std::path::Path;

use uc_core::{Quat, Vec3, WorldId};
use uc_ecs::World;
use uc_render::{HeadlessRenderer, PostEffectsState, RenderFlags};
use uc_world::{CameraBookmark, WorldSpec, instantiate_world};

/// The game's shoulder camera in open space.
fn orbit(feet: Vec3, yaw: f32, pitch: f32) -> CameraBookmark {
    let forward = Vec3::new(-yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos());
    let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    let eye = feet + Vec3::Y * 1.55 + right * 0.62 - forward * 3.1;
    CameraBookmark { name: String::new(), eye, target: eye + forward * 4.5, fov_y_deg: 65.0 }
}

/// Mean error, root mean square error (both of 255) and the part of pixels off by more than 24.
fn compare(a: &[u8], b: &[u8]) -> [f64; 3] {
    let (mut sum, mut square, mut far, mut n) = (0.0, 0.0, 0.0, 0.0);
    for (p, q) in a.chunks(4).zip(b.chunks(4)) {
        let d = (0..3).map(|i| f64::from(p[i].abs_diff(q[i]))).fold(0.0, f64::max);
        sum += d;
        square += d * d;
        far += f64::from(u8::from(d > 24.0));
        n += 1.0;
    }
    [sum / n, (square / n).sqrt(), far / n * 100.0]
}

fn save(path: &Path, rgba: &[u8], width: u32, height: u32) {
    let file = std::fs::File::create(path).expect("picture file");
    let mut enc = png::Encoder::new(file, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().expect("png").write_image_data(rgba).expect("png");
}

/// Rows: warped, true, difference times three. Left the whole picture at half size, right the
/// middle at full size.
fn sheet(path: &Path, warped: &[u8], truth: &[u8], width: u32, height: u32) {
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = (w / 2, h / 2);
    let diff: Vec<u8> = warped
        .chunks(4)
        .zip(truth.chunks(4))
        .flat_map(|(a, b)| {
            let d = |i: usize| a[i].abs_diff(b[i]).saturating_mul(3);
            [d(0), d(1), d(2), 255]
        })
        .collect();
    let mut out = Vec::with_capacity(w * ch * 3 * 4);
    for picture in [warped, truth, &diff] {
        for y in 0..ch {
            for x in 0..cw {
                for i in 0..4 {
                    let at = |x: usize, y: usize| usize::from(picture[(y * w + x) * 4 + i]);
                    let (x, y) = (x * 2, y * 2);
                    out.push(((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)) / 4) as u8);
                }
            }
            let from = ((y + h / 3) * w + w / 4) * 4;
            out.extend_from_slice(&picture[from..from + cw * 4]);
        }
    }
    save(path, &out, width, (ch * 3) as u32);
}

fn place_hero(world: &mut World, feet: Vec3, yaw: f32) {
    let id = world.primary_player().expect("player");
    let tf = world.transforms.get_mut(&id).expect("player transform");
    tf.position = feet;
    tf.rotation = Quat::from_rotation_y(yaw);
    if let Some(p) = world.players.get_mut(&id) {
        p.yaw = yaw;
        p.lantern_lit = true;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = Path::new(args.get(1).map_or("warp_lab", String::as_str)).to_owned();
    let number = |i: usize, or| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(or);
    let (width, height) = (number(2, 1920), number(3, 1080));
    std::fs::create_dir_all(&out).expect("output folder");
    let mut renderer = HeadlessRenderer::new(width, height).expect("renderer");
    let flags = RenderFlags { hud: false, ..RenderFlags::default() };
    let fx = PostEffectsState { time_secs: 2.0, ..PostEffectsState::default() };

    let places = [
        ("corridor", "stage2_edgewall_city", Vec3::new(-27.5, 0.0, -88.0), 0.0),
        ("city", "stage2_edgewall_city", Vec3::new(-20.0, 0.0, -28.0), -0.85),
        ("prologue", "stage2_edgewall_prologue", Vec3::new(0.0, 0.0, 18.0), 0.0),
    ];
    println!("place turn | mean rmse bad% for: warp, plain turn, no warp");
    for (place, file, feet, yaw) in places {
        let path = format!("games/unquenched/worlds/{file}.ron");
        let spec = WorldSpec::load_ron(Path::new(&path)).expect("world");
        let (mut world, ..) = instantiate_world(&spec, WorldId(1));
        place_hero(&mut world, feet, yaw);
        renderer.load_scenery(&spec);
        let drawn = orbit(feet, yaw, -0.08);
        let plain = renderer.render_rgba(&world, &drawn, flags, fx).expect("frame");
        save(&out.join(format!("{place}_drawn.png")), &plain, width, height);
        for guard in [0.045, 0.09, 0.2] {
            let turns = [(0.0, 0.0), (1.0, 0.0), (3.0, 0.0), (6.0, 0.0), (0.0, 1.0), (0.0, 3.0), (0.0, 6.0)];
            let shown: Vec<_> = turns
                .iter()
                .map(|(y, p): &(f32, f32)| orbit(feet, yaw + y.to_radians(), -0.08 + p.to_radians()))
                .collect();
            let mut run = |depth| {
                renderer.render_warped(&world, &drawn, &shown, flags, fx, guard, depth).expect("warp")
            };
            let (deep, flat) = (run(true), run(false));
            for (i, (y, p)) in turns.iter().enumerate() {
                let truth = renderer.render_rgba(&world, &shown[i], flags, fx).expect("frame");
                let show = |v: [f64; 3]| format!("{:5.2} {:5.2} {:5.2}", v[0], v[1], v[2]);
                println!(
                    "{place} guard {guard} yaw {y} pitch {p} | {} | {} | {}",
                    show(compare(&deep[i], &truth)),
                    show(compare(&flat[i], &truth)),
                    show(compare(&plain, &truth)),
                );
                let path = out.join(format!("{place}_g{guard}_y{y}_p{p}.png"));
                sheet(&path, &deep[i], &truth, width, height);
            }
            let t = renderer.time_warp(&world, &drawn, &shown[1], flags, guard);
            println!("{place} guard {guard} ms: off {:.2}, drawing with warp on {:.2}, warp {:.3}, warp queued behind 8 scenes {:.1}", t[0], t[1], t[2], t[3]);
        }
    }
}
