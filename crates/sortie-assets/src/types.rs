//! Runtime CPU-side representations of glTF 2.0 aircraft and cockpit assets.

use glam::{Mat4, Quat, Vec3};

/// Asset quality tier matching baked `.glb` variants (`<id>_<tier>_lod*.glb`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AircraftAssetTier {
    /// Potato tier: `1024²` albedo with baked shading, no ORM texture.
    Potato,
    /// High/Medium tier: `2048²` albedo + `1024²` packed ORM (R=AO, G=rough, B=metal).
    High,
}

impl AircraftAssetTier {
    /// Filename segment used in `data/aircraft/<id>/`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Potato => "potato",
            Self::High => "high",
        }
    }
}

/// Decoded 8-bit RGBA image (row 0 is top / glTF `t = 0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    /// Embedded glTF image name.
    pub name: String,
    /// Image width in texels.
    pub width: u32,
    /// Image height in texels.
    pub height: u32,
    /// Tightly packed RGBA8 rows (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

/// glTF 2.0 material alpha mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AlphaMode {
    /// Fully opaque surface.
    Opaque,
    /// Alpha-tested cutout with cutoff threshold.
    Mask(f32),
    /// Straight alpha blending.
    Blend,
}

/// PBR metallic-roughness material metadata parsed from glTF 2.0.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialData {
    /// Material name (e.g. `mat_airframe_atlas`, `mat_hud_combiner`).
    pub name: String,
    /// Linear RGBA base color multiplier.
    pub base_color_factor: [f32; 4],
    /// Index into [`ModelAsset::images`] for the sRGB base-color albedo texture.
    pub base_color_tex: Option<usize>,
    /// Index into [`ModelAsset::images`] for the linear ORM texture
    /// (R=occlusion, G=roughness, B=metallic).
    pub orm_tex: Option<usize>,
    /// Index into [`ModelAsset::images`] for a tangent-space normal map, if any.
    pub normal_tex: Option<usize>,
    /// Metallic multiplier (`0.0..=1.0`).
    pub metallic_factor: f32,
    /// Roughness multiplier (`0.0..=1.0`).
    pub roughness_factor: f32,
    /// Transparency mode.
    pub alpha_mode: AlphaMode,
    /// Disable back-face culling for thin wings, petals, and glass quads.
    pub double_sided: bool,
}

/// Compact interleaved vertex for textured aircraft and cockpit meshes.
///
/// Layout: `position` (12 B) + `normal` snorm8+pad (4 B) + `uv` (8 B) = **24 bytes**.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex {
    /// Node-local position in metres (canonical glTF `+Z` forward, `+Y` up, `+X` port).
    pub position: [f32; 3],
    /// Unit normal quantised to signed normalised bytes (`-127..=127`).
    pub normal: [i8; 3],
    /// glTF UV0 coordinates (`(0, 0)` at top-left texel).
    pub uv: [f32; 2],
}

impl MeshVertex {
    /// Size of one serialised vertex in bytes.
    pub const STRIDE: usize = 24;

    /// Constructs a vertex from floating-point position, normal, and UV0.
    pub fn new(position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> Self {
        let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        let n = if len > 1e-6 {
            [normal[0] / len, normal[1] / len, normal[2] / len]
        } else {
            [0.0, 1.0, 0.0]
        };
        Self {
            position,
            normal: n.map(|c| (c.clamp(-1.0, 1.0) * 127.0).round() as i8),
            uv,
        }
    }

    /// Serialises this vertex into tightly packed little-endian bytes.
    pub fn write_le(&self, out: &mut Vec<u8>) {
        for c in self.position {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend(self.normal.map(|c| c.to_le_bytes()[0]));
        out.push(0);
        for c in self.uv {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
}

/// One indexed triangle-list primitive belonging to a [`ModelNode`].
#[derive(Debug, Clone, PartialEq)]
pub struct PrimitiveData {
    /// Index into [`ModelAsset::materials`], if assigned.
    pub material: Option<usize>,
    /// Interleaved vertices in node-local space.
    pub vertices: Vec<MeshVertex>,
    /// Counter-clockwise triangle indices.
    pub indices: Vec<u32>,
}

impl PrimitiveData {
    /// Triangle count.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// One node in the glTF hierarchy (animated part, static mesh, or attachment empty).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelNode {
    /// glTF node name.
    pub name: String,
    /// Parent node index in [`ModelAsset::nodes`].
    pub parent: Option<usize>,
    /// Direct child node indices.
    pub children: Vec<usize>,
    /// Rest-pose local translation relative to parent (metres).
    pub local_translation: Vec3,
    /// Rest-pose local rotation relative to parent.
    pub local_rotation: Quat,
    /// Rest-pose local scale relative to parent.
    pub local_scale: Vec3,
    /// Mesh primitives attached to this node (empty for pure transforms/empties).
    pub primitives: Vec<PrimitiveData>,
}

impl ModelNode {
    /// Rest-pose local TRS matrix.
    pub fn local_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            self.local_scale,
            self.local_rotation,
            self.local_translation,
        )
    }
}

/// Extracted named empty attachment points in model root space.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AircraftEmpties {
    /// Center of gravity (`cg`).
    pub cg: Vec3,
    /// Pilot eye anchor (`eye_point_cockpit`).
    pub eye_point_cockpit: Vec3,
    /// Exhaust nozzle centers (`nozzle_center_*`).
    pub nozzle_centers: Vec<(String, Vec3)>,
    /// Afterburner plume anchors (`afterburner_plume*`).
    pub afterburner_plumes: Vec<(String, Vec3)>,
    /// Left wingtip contrail anchor (`contrail_L`).
    pub contrail_l: Option<Vec3>,
    /// Right wingtip contrail anchor (`contrail_R`).
    pub contrail_r: Option<Vec3>,
    /// Internal gun muzzle points (`gun_muzzle_*`).
    pub gun_muzzles: Vec<(String, Vec3)>,
    /// External weapon hardpoints (`hardpoint_*`).
    pub hardpoints: Vec<(String, Vec3)>,
    /// Wheel ground contact points (`wheel_contact_*`).
    pub wheel_contacts: Vec<(String, Vec3)>,
    /// Navigation lights (`nav_light_*`).
    pub nav_lights: Vec<(String, Vec3)>,
    /// Landing light anchor (`landing_light`).
    pub landing_light: Option<Vec3>,
    /// Chaff/flare dispenser anchor (`countermeasure_dispenser`).
    pub countermeasure_dispenser: Option<Vec3>,
    /// Damage smoke emitter points (`damage_smoke_*`).
    pub damage_smokes: Vec<(String, Vec3)>,
}

/// Metadata for one 3D cockpit display quad (`hud_combiner`, `mfd_L`, `mfd_R`, `rwr`, `ded`).
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayQuad {
    /// Node name matching the cockpit display convention.
    pub name: String,
    /// Index in [`ModelAsset::nodes`].
    pub node_index: usize,
    /// Rest-pose transform from quad-local space into cockpit root space.
    pub cockpit_from_quad: Mat4,
    /// Quad center in cockpit root space.
    pub center: Vec3,
    /// Width along quad local X (metres).
    pub width_m: f32,
    /// Height along quad local Y (metres).
    pub height_m: f32,
    /// Surface normal in cockpit root space (oriented toward the pilot).
    pub normal: Vec3,
}

/// Fully parsed glTF 2.0 model (external LOD or 3D cockpit).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelAsset {
    /// Logical label or source path for logging.
    pub label: String,
    /// Decoded embedded RGBA8 images (empty when loaded with `decode_images = false`).
    pub images: Vec<DecodedImage>,
    /// Material descriptors referencing `images`.
    pub materials: Vec<MaterialData>,
    /// Flattened node table indexed by parent/child indices.
    pub nodes: Vec<ModelNode>,
    /// Root node indices from the default scene.
    pub roots: Vec<usize>,
    /// Extracted attachment empties in model root space.
    pub empties: AircraftEmpties,
    /// Extracted 3D cockpit display quads (`hud_combiner`, `mfd_L/R`, `rwr`, `ded`).
    pub display_quads: Vec<DisplayQuad>,
    /// Total triangle count across all nodes/primitives.
    pub total_triangles: usize,
    /// Total vertex count across all nodes/primitives.
    pub total_vertices: usize,
}

impl ModelAsset {
    /// Finds a node index by exact glTF node name.
    pub fn find_node(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }

    /// Computes the rest-pose model-root transform for node `idx`.
    pub fn rest_world_matrix(&self, idx: usize) -> Mat4 {
        let mut chain = Vec::new();
        let mut cur = Some(idx);
        while let Some(i) = cur {
            chain.push(i);
            cur = self.nodes.get(i).and_then(|n| n.parent);
        }
        let mut m = Mat4::IDENTITY;
        for i in chain.into_iter().rev() {
            if let Some(node) = self.nodes.get(i) {
                m *= node.local_matrix();
            }
        }
        m
    }
}

/// Multi-LOD external aircraft asset bundle (`lod0`..`lod3` for one tier).
///
/// Images are decoded once from `lod0` and shared across `lod1..lod3` so
/// uploading the bundle avoids duplicating GPU texture memory.
#[derive(Debug, Clone)]
pub struct AircraftExternalBundle {
    /// Aircraft identifier (e.g. `"f16c"`).
    pub id: String,
    /// Loaded asset tier.
    pub tier: AircraftAssetTier,
    /// Ordered external LOD assets (`[lod0, lod1, lod2, lod3]`).
    pub lods: [ModelAsset; 4],
}
