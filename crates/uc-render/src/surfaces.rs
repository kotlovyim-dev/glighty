//! Decides what each thing in the level is made of. The shader draws the surface from this.

use uc_core::EntityId;
use uc_ecs::{PrimitiveMesh, World};
use uc_world::WorldTheme;

/// Surface kinds drawn by `ink_ember.wgsl`. Numbers must match the `S_*` constants there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum Surface {
    Plain = 0,
    Cobble = 1,
    Wall = 2,
    Dressed = 3,
    Timber = 4,
    Metal = 5,
    Cloth = 6,
    Oil = 7,
    Sandbag = 8,
    Lamp = 9,
    Roof = 10,
    RiftRock = 11,
    Character = 12,
    Window = 13,
    Rubble = 14,
    Plaster = 15,
    Crate = 16,
    Gate = 17,
    Skyline = 18,
    Barrel = 19,
    // The modern city.
    Asphalt = 20,
    Concrete = 21,
    Paving = 22,
    Corrugated = 23,
    Shutter = 24,
    /// Whole block front with its windows.
    Facade = 25,
    /// The same, far away.
    Tower = 26,
    /// The city wall.
    Bulwark = 27,
    SteelDoor = 28,
    BlastDoor = 29,
    Girder = 30,
    Drum = 31,
    CarPaint = 32,
    Pane = 33,
    /// Wire fence (seed below 0.5) or railing.
    Mesh = 34,
    /// Paint, chalk and scars on another surface.
    Mark = 35,
    /// Plate with a pictogram.
    Sign = 36,
    Beacon = 37,
    Office = 38,
    Tile = 39,
    Grass = 40,
    Ballast = 41,
    Water = 42,
    /// Ploughed land.
    Field = 43,
    /// Cups and plates. They tremble when the Rift comes.
    China = 44,
    /// Black and white floor tiles, washed every evening.
    Checker = 45,
    /// Wooden door with a pane.
    GlazedDoor = 46,
    /// Inner wall and floor. The seed says of which sort of room, see [`Look`].
    RoomWall = 47,
    RoomFloor = 48,
    /// Panelled door with a handle.
    PanelDoor = 49,
    /// Cloth moving in the air.
    Hanging = 50,
    /// Lamp shade on a cord, and the bulb in it. `ember` holds minus the height of the hook.
    Swing = 51,
    SwingLamp = 52,
}

/// Surface of a level box, from its material id and name.
///
/// Ids are not unique in the level files (21 is tent canvas, but also a thrown bell), so
/// what an entity *is* wins over its id, and the name settles sandbags.
pub(crate) fn box_surface(material_id: u32, name: &str, near_cubic: bool) -> Surface {
    if name.contains("sandbag") {
        return Surface::Sandbag;
    }
    match material_id {
        1 => Surface::Cobble,
        2 => Surface::Wall,
        3 => Surface::Dressed,
        13 if near_cubic => Surface::Crate,
        4 | 12 | 13 | 15 => Surface::Timber,
        5 | 18 => Surface::Metal,
        6 | 8 => Surface::Lamp,
        9 | 10 | 24 => Surface::RiftRock,
        11 => Surface::Oil,
        14 => Surface::Barrel,
        21 => Surface::Cloth,
        _ => Surface::Plain,
    }
}

impl Surface {
    /// Has holes, so it must not be written into depth ahead of its colour.
    pub(crate) fn cut_out(self) -> bool {
        matches!(
            self,
            Self::Mesh | Self::Mark | Self::China | Self::Hanging | Self::Swing | Self::SwingLamp
        )
    }
}

/// What sort of place a room is. Order matters: the shader gets the group numbers below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Cafe,
    Kitchen,
    Store,
    Stair,
    /// Somebody's home, and the safe room.
    Flat,
    Passage,
    Laundry,
    Tram,
    Tent,
}

impl Look {
    pub(crate) fn of(name: &str) -> Self {
        let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
        if has(&["cafe"]) {
            Self::Cafe
        } else if has(&["kitchen"]) {
            Self::Kitchen
        } else if has(&["store", "pantry", "cellar"]) {
            Self::Store
        } else if has(&["stair", "hall", "steps", "upper", "landing"]) {
            Self::Stair
        } else if has(&["laundry", "wash", "bath"]) {
            Self::Laundry
        } else if has(&["tram"]) {
            Self::Tram
        } else if has(&["tent", "medic", "quarantine", "checkpoint"]) {
            Self::Tent
        } else if has(&[
            "passage", "service", "corridor", "boiler", "tunnel", "closet", "pump",
        ]) {
            Self::Passage
        } else {
            Self::Flat
        }
    }

    /// Wall and floor patterns of `s_roomwall` and `s_roomfloor` in ink_ember.wgsl.
    pub(crate) fn patterns(self) -> (u32, u32) {
        match self {
            Self::Cafe | Self::Tent => (0, 0),
            Self::Kitchen | Self::Laundry => (1, 1),
            Self::Flat => (2, 2),
            Self::Stair | Self::Passage => (3, 3),
            Self::Tram => (4, 4),
            Self::Store => (5, 3),
        }
    }
}

/// What a city box is, told by the first word of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Block,
    Shop,
    Office,
    Tower,
    Wall,
    Garage,
    Warehouse,
    Container,
    Tent,
    School,
    Hospital,
    Fence,
    Bridge,
    Underpass,
    Road,
    Pavement,
    Yard,
    Grass,
    Rail,
    Water,
    Vehicle,
    Barrier,
    Sandbags,
    Tanktrap,
    Kiosk,
    Tramstop,
    Dumpster,
    Drum,
    Mast,
    House,
    Carriage,
    Greenhouse,
    Field,
    Embankment,
    /// Door that moves with the siren. Drawn from the live world.
    Gate,
    /// The great gate in the Wall.
    Gateway,
    /// Steel legs and beams.
    Gantry,
    Carpet,
    /// Thin upright things: ladders, posts with bells, boards.
    Post,
    /// Bunk or stretcher.
    Bunk,
    Hatch,
    /// Rails let into a street.
    Tramway,
    CafeWall,
    CafeWindow,
    CafeCounter,
    CafeTable,
    CafeChair,
    CafeDoor,
    CafeTerrace,
    CafeAwning,
    CafeFloor,
    CafeCeiling,
    CafeSign,
    RoomWall,
    RoomWindow,
    RoomFloor,
    RoomCeiling,
    /// Swings open: drawn from the live world.
    Door,
    Stairs,
    Shelf,
    Bed,
    Sofa,
    Fridge,
    Stove,
    Sink,
    Washer,
    Locker,
    Crate,
    Bin,
    Van,
    TramWall,
    TramSeat,
    TramPole,
    Grille,
    Cordon,
    /// Cheap houses in the distance.
    Backdrop,
    /// Something to pick up, see scenery/items.rs.
    Item,
}

impl Part {
    pub(crate) fn of(name: &str) -> Option<Self> {
        let has = |word: &str| name.contains(word);
        Some(match name.split_once('_')?.0 {
            // Words further on in the name tell apart what shares a first word.
            "tower" if has("gantry") || has("pipe") => Self::Gantry,
            "tower"
                if ["mast", "bellfolk", "floodlight", "water"]
                    .iter()
                    .any(|w| has(w)) =>
            {
                Self::Mast
            }
            "wall" if has("gate") => Self::Gateway,
            "field" if has("carpet") => Self::Carpet,
            "fence" if ["ladder", "post", "board"].iter().any(|w| has(w)) => Self::Post,
            "underpass" if has("bunk") => Self::Bunk,
            "tent" if has("bed") => Self::Bunk,
            "underpass" if has("hatch") => Self::Hatch,
            "bridge" if has("deck") => Self::Road,
            "rail" if has("tram") => Self::Tramway,
            "barrel" if has("ash") => Self::Drum,
            "ground" if has("north") || has("south") => Self::Grass,
            "cafe" => match name.split('_').nth(1)? {
                "wall" => Self::CafeWall,
                "window" => Self::CafeWindow,
                "counter" => Self::CafeCounter,
                "table" => Self::CafeTable,
                "chair" => Self::CafeChair,
                "door" => Self::CafeDoor,
                "terrace" => Self::CafeTerrace,
                "awning" => Self::CafeAwning,
                "floor" => Self::CafeFloor,
                "ceiling" => Self::CafeCeiling,
                "sign" => Self::CafeSign,
                _ => return None,
            },
            "room" => match name.split('_').nth(1)? {
                "wall" => Self::RoomWall,
                "window" => Self::RoomWindow,
                "floor" => Self::RoomFloor,
                "ceiling" => Self::RoomCeiling,
                _ => return None,
            },
            "tram" => match name.strip_prefix("tram_interior_")?.split('_').next()? {
                "wall" => Self::TramWall,
                "floor" => Self::RoomFloor,
                "ceiling" => Self::RoomCeiling,
                "seat" => Self::TramSeat,
                "pole" => Self::TramPole,
                "door" => Self::Door,
                "roof" => Self::RoomCeiling,
                "side" | "top" | "end" => Self::TramWall,
                "glass" => Self::RoomWindow,
                _ => Self::Item,
            },
            "item" => Self::Item,
            "table" => Self::CafeTable,
            "chair" | "stool" => Self::CafeChair,
            "door" => Self::Door,
            "stairs" => Self::Stairs,
            "shelf" => Self::Shelf,
            "bed" => Self::Bed,
            "sofa" => Self::Sofa,
            "fridge" => Self::Fridge,
            "stove" => Self::Stove,
            "sink" => Self::Sink,
            "washer" => Self::Washer,
            "locker" => Self::Locker,
            "crate" => Self::Crate,
            "bin" => Self::Bin,
            "van" => Self::Van,
            "grille" => Self::Grille,
            "cordon" => Self::Cordon,
            "backdrop" => Self::Backdrop,
            "block" => Self::Block,
            "shop" => Self::Shop,
            "office" => Self::Office,
            "tower" => Self::Tower,
            "wall" => Self::Wall,
            "garage" => Self::Garage,
            "warehouse" => Self::Warehouse,
            "container" => Self::Container,
            "tent" => Self::Tent,
            "school" => Self::School,
            "hospital" => Self::Hospital,
            "fence" => Self::Fence,
            "bridge" => Self::Bridge,
            "underpass" => Self::Underpass,
            "road" => Self::Road,
            "pavement" => Self::Pavement,
            "yard" => Self::Yard,
            "grass" => Self::Grass,
            "rail" => Self::Rail,
            "water" => Self::Water,
            "vehicle" => Self::Vehicle,
            "barrier" => Self::Barrier,
            "sandbags" => Self::Sandbags,
            "tanktrap" => Self::Tanktrap,
            "kiosk" => Self::Kiosk,
            "tramstop" => Self::Tramstop,
            "dumpster" => Self::Dumpster,
            "drum" => Self::Drum,
            "mast" => Self::Mast,
            "house" => Self::House,
            "carriage" => Self::Carriage,
            "greenhouse" => Self::Greenhouse,
            "field" => Self::Field,
            "embankment" => Self::Embankment,
            // The Threshold of the hand-made levels has a frame of its own.
            "gate" if !has("frame") => Self::Gate,
            _ => return None,
        })
    }

    fn surface(self) -> Surface {
        match self {
            Self::Block | Self::Shop | Self::School | Self::Hospital => Surface::Facade,
            Self::Office | Self::Tower => Surface::Office,
            Self::Wall | Self::Garage | Self::Bridge => Surface::Concrete,
            Self::Warehouse | Self::Container => Surface::Corrugated,
            Self::Tent => Surface::Cloth,
            Self::Fence => Surface::Mesh,
            Self::Underpass => Surface::Tile,
            Self::Road | Self::Yard => Surface::Asphalt,
            Self::Pavement => Surface::Paving,
            Self::Grass => Surface::Grass,
            Self::Rail => Surface::Ballast,
            Self::Water => Surface::Water,
            Self::Vehicle | Self::Mast | Self::Tanktrap | Self::Tramstop => Surface::Metal,
            Self::Barrier => Surface::Concrete,
            Self::Sandbags => Surface::Sandbag,
            Self::Kiosk | Self::Dumpster | Self::Carriage => Surface::CarPaint,
            Self::Drum => Surface::Drum,
            Self::House => Surface::Facade,
            Self::Greenhouse => Surface::Pane,
            Self::Field => Surface::Field,
            Self::Embankment => Surface::Grass,
            Self::Gate => Surface::Corrugated,
            Self::Gateway | Self::Hatch => Surface::SteelDoor,
            Self::Gantry | Self::Post | Self::Bunk => Surface::Metal,
            Self::Carpet => Surface::Cloth,
            Self::Tramway => Surface::Paving,
            Self::CafeWall | Self::CafeCeiling | Self::RoomWall | Self::RoomCeiling => {
                Surface::RoomWall
            }
            Self::RoomFloor => Surface::RoomFloor,
            Self::Door => Surface::PanelDoor,
            Self::Stairs => Surface::Concrete,
            Self::Crate => Surface::Crate,
            Self::Grille => Surface::Mesh,
            Self::Backdrop => Surface::Tower,
            Self::RoomWindow => Surface::Pane,
            Self::Shelf
            | Self::Bed
            | Self::Sofa
            | Self::Fridge
            | Self::Stove
            | Self::Sink
            | Self::Washer
            | Self::Locker
            | Self::Bin
            | Self::Van
            | Self::TramWall
            | Self::TramSeat
            | Self::TramPole
            | Self::Item
            | Self::Cordon => Surface::Metal,
            Self::CafeCounter | Self::CafeTable | Self::CafeChair | Self::CafeTerrace => {
                Surface::Timber
            }
            Self::CafeWindow => Surface::Pane,
            Self::CafeDoor => Surface::GlazedDoor,
            Self::CafeAwning => Surface::Cloth,
            Self::CafeFloor => Surface::RoomFloor,
            Self::CafeSign => Surface::Sign,
        }
    }

    /// Drawn in detail by scenery/city/props.rs.
    pub(crate) fn is_prop(self) -> bool {
        self.is_replaced()
            || matches!(
                self,
                Self::Kiosk
                    | Self::Dumpster
                    | Self::House
                    | Self::Greenhouse
                    | Self::Gateway
                    | Self::Gantry
                    | Self::Hatch
                    | Self::Underpass
                    | Self::Carpet
                    | Self::Tramway
            )
    }

    /// The box itself is not drawn at all: the scenery has the real shape.
    pub(crate) fn is_replaced(self) -> bool {
        matches!(
            self,
            Self::Vehicle
                | Self::Barrier
                | Self::Sandbags
                | Self::Tanktrap
                | Self::Tramstop
                | Self::Drum
                | Self::Mast
                | Self::Carriage
                | Self::Post
                | Self::Bunk
                | Self::CafeWindow
                | Self::CafeTable
                | Self::CafeChair
                | Self::CafeAwning
                | Self::RoomWindow
                | Self::Shelf
                | Self::Bed
                | Self::Sofa
                | Self::Fridge
                | Self::Stove
                | Self::Sink
                | Self::Washer
                | Self::Locker
                | Self::Bin
                | Self::Van
                | Self::TramWall
                | Self::TramSeat
                | Self::TramPole
                | Self::Cordon
        )
    }

    /// Drawn by scenery/city/rooms.rs, or needs nothing added at all.
    pub(crate) fn is_indoor(self) -> bool {
        self as u32 >= Self::RoomWall as u32
    }

    /// Drawn by scenery/city/cafe.rs.
    pub(crate) fn is_cafe(self) -> bool {
        matches!(
            self,
            Self::CafeWall
                | Self::CafeWindow
                | Self::CafeCounter
                | Self::CafeTable
                | Self::CafeChair
                | Self::CafeDoor
                | Self::CafeTerrace
                | Self::CafeAwning
                | Self::CafeFloor
                | Self::CafeCeiling
                | Self::CafeSign
        )
    }

    /// Something people live, work or store things in: gets walls dressed on all four sides.
    pub(crate) fn is_building(self) -> bool {
        matches!(
            self,
            Self::Block
                | Self::Shop
                | Self::Office
                | Self::Tower
                | Self::Garage
                | Self::Warehouse
                | Self::School
                | Self::Hospital
        )
    }
}

/// Seed of a building front. The shader picks prefab panels, brick or render from it.
pub(crate) fn facade_seed(name: &str, seed: f32) -> f32 {
    match Part::of(name) {
        Some(Part::Grille) => 0.8,
        Some(Part::Block) => seed * 0.67,
        Some(Part::Shop) => 0.47 + seed * 0.52,
        Some(Part::House) => 0.47 + seed * 0.52,
        Some(Part::School | Part::Hospital) => 0.70 + seed * 0.29,
        // Below one half the mesh shader weaves wire instead of bars.
        Some(Part::Fence) => 0.2,
        // Picture 12 of `glyph` in the shader: a cup.
        Some(Part::CafeSign) => 12.5 / 16.0,
        _ => seed,
    }
}

/// What the same box is made of in the given world. The Abyss keeps the plain mapping.
pub(crate) fn themed(surface: Surface, material_id: u32, name: &str, theme: WorldTheme) -> Surface {
    if theme == WorldTheme::AncientAbyss {
        return surface;
    }
    // Metal ribs and lamps inside tents keep their own material.
    let own = matches!(surface, Surface::Metal | Surface::Lamp | Surface::Character);
    if let Some(part) = Part::of(name)
        && (!own || matches!(part, Part::RoomWall | Part::RoomFloor | Part::RoomCeiling))
    {
        return part.surface();
    }
    match surface {
        Surface::Cobble => Surface::Asphalt,
        Surface::Dressed if name.contains("gate_frame") => Surface::Metal,
        Surface::Wall | Surface::Dressed => Surface::Concrete,
        Surface::Timber if name.contains("cart") => Surface::CarPaint,
        Surface::Timber | Surface::Metal
            if name.contains("hanging") || name.contains("beam") || name.contains("girder") =>
        {
            Surface::Girder
        }
        // Screens and posts of the street are steel; crates and barricades stay burnable wood.
        Surface::Timber if material_id == 15 && name.contains("screen") => Surface::Corrugated,
        Surface::Timber if material_id == 15 => Surface::Metal,
        Surface::Barrel => Surface::Drum,
        Surface::Gate => Surface::BlastDoor,
        other => other,
    }
}

/// True when the scenery of a modern level draws this box in its own shape.
pub(crate) fn is_replaced(name: &str, theme: WorldTheme) -> bool {
    theme == WorldTheme::ModernCity
        && (["_cup", "_buns", "_dough"].iter().any(|w| {
            name.strip_prefix("cafe_counter")
                .is_some_and(|n| n.starts_with(w))
        }) || Part::of(name).is_some_and(Part::is_replaced))
}

/// Greybox markers for things the renderer now draws itself (the hero's own lantern).
pub(crate) fn is_stand_in(name: &str) -> bool {
    name == "player_lantern_orb"
}

/// Surface of an entity in the running world. `submesh` is the part index of a custom mesh.
pub(crate) fn entity_surface(
    world: &World,
    id: EntityId,
    submesh: Option<usize>,
    theme: WorldTheme,
) -> Surface {
    let surface = plain_surface(world, id, submesh);
    if submesh.is_some() {
        return surface;
    }
    let name = world.names.get(&id).map(|n| n.0.as_str()).unwrap_or("");
    let material_id = world.styles.get(&id).map(|s| s.material_id).unwrap_or(0);
    let themed = themed(surface, material_id, name, theme);
    if theme == WorldTheme::ModernCity {
        let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
        match Part::of(name) {
            Some(Part::Door) if has(&["steel", "metal", "back", "service", "gate", "shelter"]) => {
                return Surface::SteelDoor;
            }
            Some(Part::Door) if has(&["glass", "front", "tram"]) => return Surface::GlazedDoor,
            Some(Part::Stairs) if name.contains("rail") => return Surface::Mesh,
            _ => {}
        }
    }
    let giant = matches!(world.meshes.get(&id), Some(PrimitiveMesh::Box { half_extents }) if half_extents.y > 6.0);
    if giant && themed == Surface::Concrete && matches!(Part::of(name), Some(Part::Wall)) {
        return Surface::Bulwark;
    }
    themed
}

fn plain_surface(world: &World, id: EntityId, submesh: Option<usize>) -> Surface {
    if world.players.contains_key(&id)
        || world.monsters.contains_key(&id)
        || world.npcs.contains_key(&id)
    {
        return Surface::Character;
    }
    if world.oil_pools.contains_key(&id) {
        return Surface::Oil;
    }
    if world.extraction_gates.contains_key(&id) {
        return Surface::Gate;
    }
    if world.rift_portals.contains_key(&id) {
        return Surface::RiftRock;
    }
    if world.bell_decoys.contains_key(&id) || world.remnant_pickups.contains_key(&id) {
        return Surface::Lamp;
    }
    if submesh.is_some()
        && let Some(asset) = world.mesh_assets.get(&id)
    {
        return match asset.0.as_str() {
            // Pipe frame, sheet metal, plastic crates, tins, then the tarpaulin and its cords.
            "market_stall" => match submesh {
                Some(2) => Surface::Plain,
                Some(4..) => Surface::Cloth,
                _ => Surface::Metal,
            },
            _ => Surface::Metal,
        };
    }
    let name = world.names.get(&id).map(|n| n.0.as_str()).unwrap_or("");
    let material_id = world.styles.get(&id).map(|s| s.material_id).unwrap_or(0);
    let near_cubic = match world.meshes.get(&id) {
        Some(uc_ecs::PrimitiveMesh::Box { half_extents: h }) => {
            h.max_element() < h.min_element() * 1.6
        }
        _ => false,
    };
    box_surface(material_id, name, near_cubic)
}

/// Stable 0..1 number so equal things do not look identical.
pub(crate) fn seed_of(n: u64) -> f32 {
    let mut x = n.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use uc_core::{Vec3, WorldId};
    use uc_ecs::{NameTag, PlayerState, PrimitiveMesh, SurfaceStyle, Transform3D};

    #[test]
    fn people_never_get_masonry_and_names_settle_shared_ids() {
        let mut world = World::new(WorldId(1));
        let hero = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        world.players.insert(hero, PlayerState::default());
        world.styles.insert(
            hero,
            SurfaceStyle {
                base_color: [0.3; 3],
                ember_intensity: 0.0,
                material_id: 2,
            },
        );
        assert_eq!(
            entity_surface(&world, hero, Some(0), WorldTheme::ModernCity),
            Surface::Character
        );
        assert_eq!(
            entity_surface(&world, hero, None, WorldTheme::ModernCity),
            Surface::Character
        );

        let bags = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        world
            .names
            .insert(bags, NameTag("tailor_sandbag_wing_w".into()));
        world.styles.insert(
            bags,
            SurfaceStyle {
                base_color: [0.3; 3],
                ember_intensity: 0.0,
                material_id: 3,
            },
        );
        world.meshes.insert(
            bags,
            PrimitiveMesh::Box {
                half_extents: Vec3::ONE,
            },
        );
        assert_eq!(
            entity_surface(&world, bags, None, WorldTheme::ModernCity),
            Surface::Sandbag
        );
        assert_eq!(box_surface(13, "crate_cover_01", true), Surface::Crate);
        assert_eq!(box_surface(13, "hanging_log_01", false), Surface::Timber);
    }

    #[test]
    fn only_the_city_is_modern() {
        for (kind, id, name, city) in [
            (Surface::Cobble, 1, "ground_slab", Surface::Asphalt),
            (Surface::Wall, 2, "alley_wall", Surface::Concrete),
            (
                Surface::Timber,
                15,
                "alley_screen_north",
                Surface::Corrugated,
            ),
            (Surface::Timber, 13, "hanging_log_01", Surface::Girder),
            (Surface::Timber, 13, "wood_barricade_01", Surface::Timber),
            (Surface::Gate, 18, "iron_exit_gate", Surface::BlastDoor),
            (Surface::Character, 0, "hero", Surface::Character),
        ] {
            assert_eq!(themed(kind, id, name, WorldTheme::ModernCity), city);
            assert_eq!(themed(kind, id, name, WorldTheme::AncientAbyss), kind);
        }
    }

    #[test]
    fn seeds_stay_in_range() {
        for n in 0..500 {
            assert!((0.0..1.0).contains(&seed_of(n)));
        }
    }
}
