//! Deterministic city generator: a small hand-written [`CityPlan`] in, a full [`WorldSpec`] out.
//!
//! The plan holds what a designer cares about: districts, streets, blocks, landmarks, villages,
//! people and story points. The generator fills blocks with buildings, keeps streets and squares
//! clear, puts up the Wall with its gates and closes the edge of the world.
//!
//! Plans are drawn from above: `x` grows to the east, `z` to the south. Rectangles are
//! `(west, north, east, south)`.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uc_core::{DeterministicRng, RiftCategory, RngService, RunSeed, Vec3, ZoneId};

use crate::{
    AreaSpec, CameraBookmark, DestructiblePlacement, ExtractionGateSpec, HidingSpotSpec,
    InspectableSpec, MarkerSpec, MonsterSpawnSpec, NpcSpawnSpec, OilPoolSpec, PointLightSpec,
    RiftPortalSpec, SirenGateSpec, StaticBoxSpec, StoryStep, WorldSpec, WorldTheme, ZoneConnector, ZoneSpec,
};

/// `(west, north, east, south)` in meters.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Rect(pub f32, pub f32, pub f32, pub f32);

impl Rect {
    fn around(x: f32, z: f32, half: f32) -> Self {
        Rect(x - half, z - half, x + half, z + half)
    }

    pub fn width(self) -> f32 {
        self.2 - self.0
    }

    pub fn depth(self) -> f32 {
        self.3 - self.1
    }

    fn overlaps(self, o: Rect) -> bool {
        self.0 < o.2 && self.2 > o.0 && self.1 < o.3 && self.3 > o.1
    }

    fn inset(self, by: f32) -> Self {
        Rect(self.0 + by, self.1 + by, self.2 - by, self.3 - by)
    }

    /// The largest rectangle left after cutting `o` out of `self`.
    fn without(self, o: Rect) -> Rect {
        let area = |r: &Rect| r.width().max(0.0) * r.depth().max(0.0);
        [
            Rect(self.0, self.1, o.0, self.3),
            Rect(o.2, self.1, self.2, self.3),
            Rect(self.0, self.1, self.2, o.1),
            Rect(self.0, o.3, self.2, self.3),
        ]
        .into_iter()
        .max_by(|a, b| area(a).total_cmp(&area(b)))
        .expect("four candidates")
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DistrictPlan {
    pub id: String,
    pub bounds: Rect,
    pub danger: RiftCategory,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RiverPlan {
    pub north: f32,
    pub south: f32,
    /// Centre `x` and width of each bridge.
    pub bridges: Vec<(f32, f32)>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    North,
    South,
    West,
    East,
}

/// An opening in the Wall with a shutter that falls when the siren sounds.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CityGatePlan {
    pub name: String,
    pub side: Side,
    /// Position along that side of the Wall.
    pub at: f32,
    pub width: f32,
    pub height: f32,
}

/// A street along the map axes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StreetPlan {
    pub name: String,
    /// Name prefix of the surface: `road`, `pavement`, `yard`, `field`, ...
    pub kind: String,
    pub area: Rect,
}

/// A street that runs at any angle, such as the ones leaving the round square.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DiagonalPlan {
    pub name: String,
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub width: f32,
    /// Has tram tracks along the middle.
    #[serde(default)]
    pub tram: bool,
}

/// A round square: pavement in the middle, a ring road around it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RoundPlan {
    pub name: String,
    pub center: (f32, f32),
    pub pavement_radius: f32,
    pub road_radius: f32,
}

/// How a block is filled. Sizes are `(smallest, largest)` in meters.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum BlockFill {
    /// Buildings around the edge with entries of `gate` meters between them and a yard inside.
    Courtyard {
        depth: f32,
        lot: (f32, f32),
        height: (f32, f32),
        gate: f32,
    },
    /// Rows running west to east with lanes between them and a gap after every second building.
    Rows {
        depth: f32,
        lane: f32,
        lot: (f32, f32),
        height: (f32, f32),
        gap: f32,
    },
    /// Loose buildings, one in every `spacing` meters at most.
    Scatter {
        spacing: f32,
        size: (f32, f32),
        height: (f32, f32),
        count: u32,
    },
    /// Nothing is built; the plan's own props stand here.
    Open,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BlockPlan {
    pub name: String,
    /// Building name prefix, which decides how it is drawn: `block`, `shop`, `house`, ...
    pub kind: String,
    /// Surface of the yard: `yard`, `grass`, `field` or `pavement`.
    pub ground: String,
    pub area: Rect,
    pub fill: BlockFill,
}

/// One hand-placed box. Its base stands on `y`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PropPlan {
    pub name: String,
    pub at: (f32, f32),
    /// West-east, height, north-south.
    pub size: (f32, f32, f32),
    #[serde(default)]
    pub y: f32,
    #[serde(default = "mid_grey")]
    pub shade: f32,
    #[serde(default)]
    pub ember: f32,
    #[serde(default = "metal")]
    pub material: u32,
    #[serde(default = "solid")]
    pub collidable: bool,
    /// Drawn with this model, which stands on the ground by itself.
    #[serde(default)]
    pub mesh_asset: Option<String>,
}

fn mid_grey() -> f32 {
    0.30
}

fn metal() -> u32 {
    5
}

fn solid() -> bool {
    true
}

/// The editable description of a city and the villages around it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CityPlan {
    pub name: String,
    pub seed: u64,
    /// Distance from the centre to the inner face of the Wall.
    pub half_size: f32,
    pub wall_height: f32,
    /// Everything the player can ever reach, villages included.
    pub outer: Rect,
    pub calm_limit_s: Option<f32>,
    pub river: RiverPlan,
    pub gates: Vec<CityGatePlan>,
    pub districts: Vec<DistrictPlan>,
    /// Pairs of districts one can walk between.
    pub links: Vec<(String, String)>,
    pub streets: Vec<StreetPlan>,
    pub diagonals: Vec<DiagonalPlan>,
    pub rounds: Vec<RoundPlan>,
    pub blocks: Vec<BlockPlan>,
    /// Never built over by the generator.
    pub keep_clear: Vec<Rect>,
    pub props: Vec<PropPlan>,
    /// Doors inside the city that move at the siren. The Wall's gates are added to these.
    pub siren_gates: Vec<SirenGateSpec>,

    pub spawn_district: String,
    pub objective_district: String,
    pub player_spawn: Vec3,
    pub player_mesh_asset: Option<String>,
    pub destructibles: Vec<DestructiblePlacement>,
    pub hiding_spots: Vec<HidingSpotSpec>,
    pub lights: Vec<PointLightSpec>,
    pub cameras: Vec<CameraBookmark>,
    pub monsters: Vec<MonsterSpawnSpec>,
    pub oil_pools: Vec<OilPoolSpec>,
    pub extraction_gate: Option<ExtractionGateSpec>,
    pub npcs: Vec<NpcSpawnSpec>,
    pub rift_portals: Vec<RiftPortalSpec>,
    pub inspectables: Vec<InspectableSpec>,
    pub areas: Vec<AreaSpec>,
    pub markers: Vec<MarkerSpec>,
    #[serde(default)]
    pub story: Vec<StoryStep>,
}

#[derive(Error, Debug)]
pub enum CityError {
    #[error("failed to read city plan: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to parse city plan: {0}")]
    Parse(#[from] ron::error::SpannedError),
    #[error("failed to write world: {0}")]
    Write(#[from] ron::Error),
}

impl CityPlan {
    pub fn load_ron(path: &std::path::Path) -> Result<Self, CityError> {
        Ok(ron::from_str(&std::fs::read_to_string(path)?)?)
    }
}

const WALL_THICKNESS: f32 = 10.0;
/// Heights of the flat ground layers, spaced so they never flicker against each other and low
/// enough that nobody's shoes sink in.
const BLOCK_TOP: f32 = 0.008;
const YARD_TOP: f32 = 0.014;
const STREET_TOP: f32 = 0.020;
const CROSS_STREET_TOP: f32 = 0.026;
const DIAGONAL_TOP: f32 = 0.032;
const RING_TOP: f32 = 0.038;
const SQUARE_TOP: f32 = 0.044;
const RAIL_TOP: f32 = 0.052;
const WATER_TOP: f32 = -1.3;
/// Anything smaller than this left over from trimming is not worth a building.
const MIN_BUILDING: f32 = 4.0;

struct Builder {
    boxes: Vec<StaticBoxSpec>,
    rng: DeterministicRng,
    clear: Vec<Rect>,
    counter: u32,
}

impl Builder {
    fn range(&mut self, (lo, hi): (f32, f32)) -> f32 {
        // Whole half-meters keep walls on the nav grid.
        ((lo + (hi - lo) * self.rng.next_f32()) * 2.0).round() / 2.0
    }

    fn solid(&mut self, name: String, r: Rect, bottom: f32, top: f32, shade: f32, material: u32) {
        self.boxes.push(StaticBoxSpec {
            name,
            center: Vec3::new((r.0 + r.2) / 2.0, (bottom + top) / 2.0, (r.1 + r.3) / 2.0),
            half_extents: Vec3::new(r.width() / 2.0, (top - bottom) / 2.0, r.depth() / 2.0),
            base_color: [shade, shade * 1.01, shade * 1.05],
            ember_intensity: 0.0,
            material_id: material,
            collidable: true,
            mesh_asset: None,
            yaw: 0.0,
        });
    }

    fn flat(&mut self, name: String, r: Rect, top: f32, shade: f32) {
        self.solid(name, r, top - 0.02, top, shade, 1);
        self.boxes.last_mut().expect("just added").collidable = false;
    }

    fn flat_turned(&mut self, name: String, r: Rect, yaw: f32, top: f32, shade: f32) {
        self.flat(name, r, top, shade);
        self.boxes.last_mut().expect("just added").yaw = yaw;
    }

    /// Puts up a building, trimmed so it stays out of everything that must remain clear.
    fn building(&mut self, kind: &str, place: &str, mut r: Rect, height: f32) -> bool {
        let smallest = MIN_BUILDING.min(r.width()).min(r.depth());
        for _ in 0..16 {
            if r.width() < smallest || r.depth() < smallest {
                return false;
            }
            let Some(cut) = self.clear.iter().copied().find(|c| r.overlaps(*c)) else {
                let shade = 0.27 + 0.10 * self.rng.next_f32();
                self.counter += 1;
                let name = format!("{kind}_{place}_{:04}", self.counter);
                self.solid(name, r, 0.0, height, shade, 2);
                return true;
            };
            r = r.without(cut);
        }
        false
    }

    fn fill(&mut self, block: &BlockPlan) {
        let r = block.area.inset(1.5);
        match &block.fill {
            BlockFill::Open => {}
            BlockFill::Rows {
                depth,
                lane,
                lot,
                height,
                gap,
            } => {
                let mut z = r.1;
                while z + depth <= r.3 + 0.01 {
                    let mut x = r.0;
                    let mut since_gap = u32::from(self.rng.next_f32() < 0.5);
                    while x + MIN_BUILDING <= r.2 {
                        let east = (x + self.range(*lot)).min(r.2);
                        let h = self.range(*height);
                        self.building(&block.kind, &block.name, Rect(x, z, east, z + depth), h);
                        x = east;
                        since_gap += 1;
                        if since_gap == 2 {
                            since_gap = 0;
                            x += gap;
                        }
                    }
                    z += depth + lane;
                }
            }
            BlockFill::Scatter {
                spacing,
                size,
                height,
                count,
            } => {
                let mut left = *count;
                let mut z = r.1;
                while z + spacing <= r.3 + 0.01 {
                    let mut x = r.0;
                    while x + spacing <= r.2 + 0.01 && left > 0 {
                        let (w, d) = (self.range(*size), self.range(*size));
                        let dx = self.range((1.0, (spacing - w - 1.0).max(1.0)));
                        let dz = self.range((1.0, (spacing - d - 1.0).max(1.0)));
                        let h = self.range(*height);
                        let r = Rect(x + dx, z + dz, x + dx + w, z + dz + d);
                        if self.building(&block.kind, &block.name, r, h) {
                            left -= 1;
                        }
                        x += spacing;
                    }
                    z += spacing;
                }
            }
            BlockFill::Courtyard {
                depth,
                lot,
                height,
                gate,
            } => {
                let d = *depth;
                // North and south sides take the corners, the others fit between them.
                for (side, along_x) in [
                    (Rect(r.0, r.1, r.2, r.1 + d), true),
                    (Rect(r.0, r.3 - d, r.2, r.3), true),
                    (Rect(r.0, r.1 + d + gate, r.0 + d, r.3 - d - gate), false),
                    (Rect(r.2 - d, r.1 + d + gate, r.2, r.3 - d - gate), false),
                ] {
                    let (from, to) = if along_x {
                        (side.0, side.2)
                    } else {
                        (side.1, side.3)
                    };
                    let mut at = from;
                    while at + MIN_BUILDING <= to {
                        let mut end = (at + self.range(*lot)).min(to);
                        if to - end < gate + MIN_BUILDING {
                            end = to;
                        }
                        let part = if along_x {
                            Rect(at, side.1, end, side.3)
                        } else {
                            Rect(side.0, at, side.2, end)
                        };
                        let h = self.range(*height);
                        self.building(&block.kind, &block.name, part, h);
                        at = end + gate;
                    }
                }
            }
        }
    }

    /// The Wall along one side, split at its gates, with a lintel over each opening.
    fn wall_side(&mut self, plan: &CityPlan, side: Side, gates: &mut Vec<SirenGateSpec>) {
        let (s, t, top) = (plan.half_size, WALL_THICKNESS, plan.wall_height);
        // Two sides take the corners.
        let (code, from, to) = match side {
            Side::North => ("n", -s - t, s + t),
            Side::South => ("s", -s - t, s + t),
            Side::West => ("w", -s, s),
            Side::East => ("e", -s, s),
        };
        let place = |a: f32, b: f32, inner: f32, outer: f32| match side {
            Side::North => Rect(a, -s - outer, b, -s - inner),
            Side::South => Rect(a, s + inner, b, s + outer),
            Side::West => Rect(-s - outer, a, -s - inner, b),
            Side::East => Rect(s + inner, a, s + outer, b),
        };
        let mut openings: Vec<&CityGatePlan> =
            plan.gates.iter().filter(|g| g.side == side).collect();
        openings.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut at = from;
        let mut index = 0;
        for stop in openings
            .iter()
            .map(|g| (g.at - g.width / 2.0, g.at + g.width / 2.0))
            .chain([(to, to)])
        {
            let parts = ((stop.0 - at) / 60.0).ceil().max(1.0);
            let len = (stop.0 - at) / parts;
            for i in 0..parts as u32 {
                let a = at + len * i as f32;
                let name = format!("wall_city_{code}_{index:02}");
                self.solid(name, place(a, a + len, 0.0, t), -2.0, top, 0.34, 2);
                index += 1;
            }
            at = stop.1;
        }
        for g in openings {
            let (a, b) = (g.at - g.width / 2.0, g.at + g.width / 2.0);
            let name = format!("wall_lintel_{}", g.name);
            self.solid(name, place(a, b, 0.0, t), g.height, top, 0.32, 2);
            let shutter = place(a, b, t / 2.0 - 0.5, t / 2.0 + 0.5);
            gates.push(SirenGateSpec {
                name: format!("gate_{}", g.name),
                center: Vec3::new(
                    (shutter.0 + shutter.2) / 2.0,
                    g.height / 2.0,
                    (shutter.1 + shutter.3) / 2.0,
                ),
                half_extents: Vec3::new(
                    shutter.width() / 2.0,
                    g.height / 2.0,
                    shutter.depth() / 2.0,
                ),
                open_offset: Vec3::new(0.0, g.height, 0.0),
                shuts_on_siren: true,
            });
        }
    }

    /// Banks fenced from `west` to `east`, with a deck and railings at every bridge between.
    fn river_reach(&mut self, river: &RiverPlan, west: f32, east: f32, code: &str) {
        let mut bridges: Vec<(f32, f32)> = river
            .bridges
            .iter()
            .copied()
            .filter(|(x, _)| *x > west && *x < east)
            .collect();
        bridges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut bank = west;
        for (i, (x, width)) in bridges.iter().chain([&(east, 0.0)]).enumerate() {
            let (a, b) = (x - width / 2.0, x + width / 2.0);
            for (side, z) in [("n", river.north), ("s", river.south)] {
                let r = Rect(bank, z - 0.2, a, z + 0.2);
                let name = format!("fence_river_{code}_{side}_{i}");
                self.solid(name, r, -1.5, 1.2, 0.26, 2);
            }
            bank = b;
            if *width == 0.0 {
                break;
            }
            let deck = Rect(a, river.north, b, river.south);
            self.solid(format!("bridge_deck_{code}_{i}"), deck, -0.5, 0.0, 0.30, 1);
            for (side, rail) in [("w", a), ("e", b)] {
                let r = Rect(rail - 0.2, river.north, rail + 0.2, river.south);
                let name = format!("bridge_rail_{code}_{i}_{side}");
                self.solid(name, r, 0.0, 1.2, 0.30, 2);
            }
        }
    }

    /// The end of the world: an earth bank with a higher one behind it.
    fn outer_edge(&mut self, plan: &CityPlan) {
        let o = plan.outer;
        let wall = plan.half_size + WALL_THICKNESS;
        for (step, (near, far, top)) in [(0.0, 6.0, 3.5), (6.0, 14.0, 8.0)].into_iter().enumerate()
        {
            for (code, r) in [
                ("w", Rect(o.0 - far, o.1 - far, o.0 - near, o.3 + far)),
                ("e", Rect(o.2 + near, o.1 - far, o.2 + far, o.3 + far)),
                ("s", Rect(o.0 - near, o.3 + near, o.2 + near, o.3 + far)),
                ("nw", Rect(o.0 - near, o.1 - far, -wall, o.1 - near)),
                ("ne", Rect(wall, o.1 - far, o.2 + near, o.1 - near)),
            ] {
                let name = format!("embankment_edge_{code}_{step}");
                self.solid(name, r, -2.0, top, 0.20 + 0.03 * step as f32, 1);
            }
        }
    }
}

/// Builds the whole city. The same plan always gives the same world, box for box.
pub fn build_city(plan: &CityPlan) -> WorldSpec {
    let mut b = Builder {
        boxes: Vec::new(),
        rng: DeterministicRng::new(RunSeed(plan.seed)),
        clear: plan.keep_clear.clone(),
        counter: 0,
    };
    let s = plan.half_size;
    let river = &plan.river;
    let o = plan.outer;

    // What may not be built over: streets, squares, props, and every place the story needs.
    for prop in plan.props.iter().filter(|p| p.collidable && p.y < 2.5) {
        let (w, d) = (prop.size.0 / 2.0 + 1.5, prop.size.2 / 2.0 + 1.5);
        let (x, z) = prop.at;
        b.clear.push(Rect(x - w, z - d, x + w, z + d));
    }
    b.clear
        .extend(plan.streets.iter().map(|street| street.area));
    for d in &plan.diagonals {
        let (dx, dz) = (d.to.0 - d.from.0, d.to.1 - d.from.1);
        let steps = (dx.hypot(dz) / 2.0).ceil().max(1.0);
        for i in 0..=steps as u32 {
            let t = i as f32 / steps;
            let (x, z) = (d.from.0 + dx * t, d.from.1 + dz * t);
            b.clear.push(Rect::around(x, z, d.width / 2.0));
        }
    }
    for round in &plan.rounds {
        let (cx, cz) = round.center;
        let r = round.road_radius + 1.5;
        let mut dz = -r;
        while dz < r {
            let half = (r * r - (dz + 1.0) * (dz + 1.0)).max(0.0).sqrt();
            b.clear
                .push(Rect(cx - half, cz + dz, cx + half, cz + dz + 2.0));
            dz += 2.0;
        }
    }
    let points = (plan.npcs.iter().map(|n| n.position))
        .chain(plan.npcs.iter().flat_map(|n| n.route.clone()))
        .chain(plan.inspectables.iter().map(|i| i.position))
        .chain(plan.markers.iter().map(|m| m.position))
        .chain(plan.hiding_spots.iter().map(|h| h.position))
        .chain(plan.monsters.iter().flat_map(|m| m.patrol_points.clone()))
        .chain([plan.player_spawn]);
    b.clear.extend(points.map(|p| Rect::around(p.x, p.z, 1.6)));

    // Ground, river, bridges.
    let (gw, ge) = (o.0 - 14.0, o.2 + 14.0);
    for (name, r) in [
        ("ground_north", Rect(gw, o.1 - 14.0, ge, river.north)),
        ("ground_south", Rect(gw, river.south, ge, o.3 + 14.0)),
    ] {
        b.solid(name.into(), r, -0.5, 0.0, 0.23, 1);
    }
    b.flat(
        "water_river".into(),
        Rect(gw, river.north, ge, river.south),
        WATER_TOP,
        0.12,
    );
    b.river_reach(river, -s, s, "city");
    b.river_reach(river, o.0, -s - WALL_THICKNESS, "west");
    b.river_reach(river, s + WALL_THICKNESS, o.2, "east");

    let mut siren_gates = plan.siren_gates.clone();
    for side in [Side::North, Side::South, Side::West, Side::East] {
        b.wall_side(plan, side, &mut siren_gates);
    }
    b.outer_edge(plan);

    // Surfaces.
    for street in &plan.streets {
        let r = street.area;
        let top = if r.width() >= r.depth() {
            STREET_TOP
        } else {
            CROSS_STREET_TOP
        };
        let shade = match street.kind.as_str() {
            "road" => 0.17,
            "field" => 0.20,
            _ => 0.28,
        };
        b.flat(format!("{}_{}", street.kind, street.name), r, top, shade);
    }
    for d in &plan.diagonals {
        let (dx, dz) = (d.to.0 - d.from.0, d.to.1 - d.from.1);
        let (cx, cz) = (d.from.0 + dx / 2.0, d.from.1 + dz / 2.0);
        let half = dx.hypot(dz) / 2.0;
        let strip = |w: f32| Rect(cx - half, cz - w / 2.0, cx + half, cz + w / 2.0);
        let yaw = (-dz).atan2(dx);
        let name = format!("road_{}", d.name);
        b.flat_turned(name, strip(d.width), yaw, DIAGONAL_TOP, 0.17);
        if d.tram {
            b.flat_turned(format!("rail_{}", d.name), strip(2.4), yaw, RAIL_TOP, 0.22);
        }
    }
    for round in &plan.rounds {
        // Strips between opposite edges of a 24-sided figure: together they make a circle.
        let turn = std::f32::consts::PI / 12.0;
        let (cx, cz) = round.center;
        for (kind, radius, top, shade) in [
            ("road", round.road_radius, RING_TOP, 0.17),
            ("pavement", round.pavement_radius, SQUARE_TOP, 0.31),
        ] {
            for i in 0..12 {
                let name = format!("{kind}_{}_{i}", round.name);
                let (long, wide) = (radius * (turn / 2.0).cos(), radius * (turn / 2.0).sin());
                let strip = Rect(cx - long, cz - wide, cx + long, cz + wide);
                b.flat_turned(name, strip, i as f32 * turn, top, shade);
            }
        }
    }
    for block in &plan.blocks {
        if block.ground != "field" {
            b.flat(
                format!("pavement_{}_kerb", block.name),
                block.area,
                BLOCK_TOP,
                0.28,
            );
        }
        let shade = if block.ground == "yard" { 0.25 } else { 0.20 };
        let yard = block.area.inset(2.5);
        b.flat(
            format!("{}_{}", block.ground, block.name),
            yard,
            YARD_TOP,
            shade,
        );
    }

    for block in &plan.blocks {
        b.fill(block);
    }
    for prop in &plan.props {
        let (w, h, d) = prop.size;
        // Models are anchored at their feet, plain boxes at their middle.
        let (y, half_y) = if prop.mesh_asset.is_some() {
            (prop.y, h)
        } else {
            (prop.y + h / 2.0, h / 2.0)
        };
        b.boxes.push(StaticBoxSpec {
            name: prop.name.clone(),
            center: Vec3::new(prop.at.0, y, prop.at.1),
            half_extents: Vec3::new(w / 2.0, half_y, d / 2.0),
            base_color: [prop.shade, prop.shade * 1.01, prop.shade * 1.05],
            ember_intensity: prop.ember,
            material_id: prop.material,
            collidable: prop.collidable,
            mesh_asset: prop.mesh_asset.clone(),
            yaw: 0.0,
        });
    }

    WorldSpec {
        name: plan.name.clone(),
        theme: WorldTheme::ModernCity,
        spawn_zone: ZoneId(plan.spawn_district.clone()),
        objective_zone: ZoneId(plan.objective_district.clone()),
        player_spawn: plan.player_spawn,
        player_mesh_asset: plan.player_mesh_asset.clone(),
        zones: plan
            .districts
            .iter()
            .map(|d| ZoneSpec {
                id: ZoneId(d.id.clone()),
                danger_tier: d.danger,
                has_stalker: false,
                bounds_min: Vec3::new(d.bounds.0, -0.5, d.bounds.1),
                bounds_max: Vec3::new(d.bounds.2, plan.wall_height, d.bounds.3),
            })
            .collect(),
        connectors: plan
            .links
            .iter()
            .map(|(from, to)| ZoneConnector {
                from: ZoneId(from.clone()),
                to: ZoneId(to.clone()),
                width: 8.0,
                height: 6.0,
                kind: "street".into(),
                bidirectional: true,
            })
            .collect(),
        static_boxes: b.boxes,
        destructibles: plan.destructibles.clone(),
        hiding_spots: plan.hiding_spots.clone(),
        lights: plan.lights.clone(),
        cameras: plan.cameras.clone(),
        monsters: plan.monsters.clone(),
        oil_pools: plan.oil_pools.clone(),
        extraction_gate: plan.extraction_gate.clone(),
        npcs: plan.npcs.clone(),
        rift_portals: plan.rift_portals.clone(),
        inspectables: plan.inspectables.clone(),
        areas: plan.areas.clone(),
        markers: plan.markers.clone(),
        siren_gates,
        calm_limit_s: plan.calm_limit_s,
        doors: Vec::new(),
        fixtures: Vec::new(),
        power: Vec::new(),
        storeys: Vec::new(),
        story: plan.story.clone(),
        start_step: 0,
    }
}

/// The world file as text: one line per box, Windows line ends like the rest of the project.
pub fn world_to_ron(spec: &WorldSpec, plan_file: &str) -> Result<String, CityError> {
    let config = ron::ser::PrettyConfig::new()
        .depth_limit(2)
        .new_line("\r\n".into())
        .indentor("    ".into());
    let body = ron::ser::to_string_pretty(spec, config)?;
    Ok(format!(
        "// Generated by `uniquecore build-city {plan_file}`. Edit the plan, not this file.\r\n{body}\r\n"
    ))
}
