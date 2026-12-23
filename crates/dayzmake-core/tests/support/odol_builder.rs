//! Test helper: a synthetic ODOL model written byte by byte from `docs/superpowers/specs/2026-11-16-odol-v56-layout.md`
//! and, for versions 53 to 55, from the differences in `docs/superpowers/specs/2026-12-22-odol-v53-v55-layout.md`.
//!
//! The model is hand made: two LODs, a model-level skeleton and animations, and in the first LOD a proxy, two
//! textures, a material with one stage, a section, a named selection and a property. The second LOD holds a
//! named selection whose index arrays are big enough (1200 bytes) to be stored LZO compressed.
//! A few knobs let a test corrupt one thing at a time.
//!
//! [`build_mesh`] writes another model: two LODs whose vertex tables, faces, sections, proxies and named
//! selections are the values a test gives it, so that a test can check what the reader decodes.

#![expect(
    clippy::similar_names,
    reason = "test helper building a small model from constants"
)]
#![allow(
    dead_code,
    reason = "shared by several test crates; not all of them use every helper"
)]

/// A size or offset of the small synthetic model as `u32`; the model is far below the limit.
fn u32_of(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A small number as `u16`; the callers pass values below 4.
fn u16_of(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// Number of `u16` entries of the compressed arrays in LOD 1 (1200 bytes, above the 1024 byte threshold).
pub const BIG_ARRAY: usize = 600;

/// What to corrupt in an otherwise valid model.
#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches of a test builder"
)]
pub struct Knobs {
    /// The ODOL version: the header says it and the body has its layout. 56 by default.
    pub version: u32,
    /// Writes this version in the header instead of `version`, over the body of `version`.
    pub header_version: Option<u32>,
    /// Writes each material with this version; by default 15 in an ODOL v53 model and 20 in the others.
    pub material_version: Option<u32>,
    /// Writes this `lod_count` (the arrays that follow keep two entries).
    pub lod_count: Option<u32>,
    /// Writes this as the start of LOD 1 instead of its real offset.
    pub lod1_start: Option<u32>,
    /// Leaves the NUL of the property class string out (the file ends in that string).
    pub unterminated_property_class: bool,
    /// Declares the big array in LOD 1 with this many elements and no bytes at all.
    pub huge_array: Option<u32>,
    /// The LZO stream of the big array in LOD 1 ends after half of the declared size.
    pub lzo_short: bool,
    /// The LZO stream of the big array in LOD 1 decompresses to twice the declared size.
    pub lzo_overrun: bool,
    /// The stage texture of the material in LOD 0 is the same file as a texture of the LOD.
    pub repeat_texture: bool,
    /// The selection name in LOD 0 contains an ESC control character.
    pub control_char_name: bool,
    /// The material in LOD 0 has an empty name (a built-in material).
    pub empty_material_name: bool,
    /// The material in LOD 0 is listed twice.
    pub repeat_material: bool,
    /// The model has no skeleton (an empty name, no bones).
    pub no_skeleton: bool,
    /// The property class and damage strings are empty.
    pub empty_class_damage: bool,
    /// No animations, and the LODs have no proxies, textures, materials, selections or properties.
    pub bare: bool,
    /// Writes this many LODs, all copies of LOD 0 one after the other, each declaring its end as the end of the file.
    pub repeat_lod0_to_eof: Option<usize>,
    /// Writes this bounding centre instead of zero.
    pub centre: Option<[f32; 3]>,
    /// Clears the flag `auto_center`, which is set by default.
    pub no_auto_center: bool,
    /// Writes this visual box instead of the bounding box.
    pub visual_box: Option<([f32; 3], [f32; 3])>,
    /// Writes these `(bone, parent)` pairs as the skeleton instead of `bone_a` and its child `bone_b`.
    pub bones: Option<&'static [(&'static str, &'static str)]>,
    /// Writes the hide animation as this.
    pub hide: Option<HideAnimation>,
    /// Writes this many more copies of the hide animation class.
    pub extra_hides: usize,
    /// Writes the first bone of the skeleton with a name of this many bytes.
    pub long_bone_name: Option<usize>,
    /// Writes these hide animations in place of the one of `hide`, as (name, source, bone index).
    pub named_hides: Option<&'static [(&'static str, &'static str, i32)]>,
}

impl Default for Knobs {
    fn default() -> Self {
        Self {
            version: 56,
            header_version: None,
            material_version: None,
            lod_count: None,
            lod1_start: None,
            unterminated_property_class: false,
            huge_array: None,
            lzo_short: false,
            lzo_overrun: false,
            repeat_texture: false,
            control_char_name: false,
            empty_material_name: false,
            repeat_material: false,
            no_skeleton: false,
            empty_class_damage: false,
            bare: false,
            repeat_lod0_to_eof: None,
            centre: None,
            no_auto_center: false,
            visual_box: None,
            bones: None,
            hide: None,
            extra_hides: 0,
            long_bone_name: None,
            named_hides: None,
        }
    }
}

/// The hide animation of the model, with the source `hide`.
#[derive(Clone, Copy)]
pub struct HideAnimation {
    /// The bone index in the animations-to-bones block of each of the two LODs; -1 for no bone.
    pub bones: [i32; 2],
    pub min_value: f32,
    pub max_value: f32,
    pub source_address: u32,
    pub hide_value: f32,
}

impl Default for HideAnimation {
    fn default() -> Self {
        Self {
            bones: [1, 1],
            min_value: 0.0,
            max_value: 1.0,
            source_address: 0,
            hide_value: 0.01,
        }
    }
}

/// The little endian writer of the model.
#[derive(Default)]
pub struct Out(pub Vec<u8>);

impl Out {
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
    pub fn zeros(&mut self, n: usize) {
        self.0.resize(self.0.len() + n, 0);
    }
    pub fn cstr(&mut self, s: &str) {
        self.bytes(s.as_bytes());
        self.u8(0);
    }
    pub fn vec3(&mut self, v: [f32; 3]) {
        for c in v {
            self.f32(c);
        }
    }
    pub fn matrix(&mut self) {
        // identity orientation, position (1, 2, 3)
        for v in [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 3.0] {
            self.f32(v);
        }
    }
    pub fn pos(&self) -> usize {
        self.0.len()
    }
    pub fn patch_u32(&mut self, at: usize, v: u32) {
        self.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// A compressed array: the element count is written by the caller, this writes the bytes. They are LZO
    /// compressed (with the end marker, no length) when there are at least 1024 of them.
    pub fn compressed(&mut self, data: &[u8]) {
        if data.len() >= 1024 {
            let stream = lzo1x::compress(data, lzo1x::CompressLevel::default());
            self.bytes(&stream);
        } else {
            self.bytes(data);
        }
    }
    /// `u32 count` + a compressed array of `u16`.
    pub fn index_array(&mut self, values: &[u16]) {
        self.u32(u32_of(values.len()));
        let mut raw = Vec::new();
        for v in values {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        self.compressed(&raw);
    }
}

fn model_info(o: &mut Out, knobs: Knobs) {
    o.u32(0); // index
    o.f32(1.0); // mem_lod_sphere
    o.f32(1.0); // geo_lod_sphere
    o.u32(0); // remarks
    o.u32(0); // and_hints
    o.u32(0); // or_hints
    o.vec3([0.0; 3]); // aiming_center
    o.u32(0xff00_0000); // map_icon_color
    o.u32(0xff00_0000); // map_selected_color
    o.f32(-10.0); // view_density
    o.vec3([-1.0, -2.0, -3.0]); // bbox_min
    o.vec3([1.0, 2.0, 3.0]); // bbox_max
    let (visual_min, visual_max) = knobs
        .visual_box
        .unwrap_or(([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]));
    o.vec3(visual_min); // bbox_visual_min
    o.vec3(visual_max); // bbox_visual_max
    o.vec3(knobs.centre.unwrap_or([0.0; 3])); // bounding_center
    o.vec3([0.0; 3]); // geometry_center
    o.vec3([0.0; 3]); // center_of_mass
    o.zeros(36); // inverse_inertia
    for b in [u8::from(!knobs.no_auto_center), 0, 1, 1, 1] {
        o.u8(b); // auto_center, lock_auto_center, can_occlude, can_be_occluded, (unknown)
    }
    // the floats: 8 in version 56, 7 before
    let floats = if knobs.version >= 56 { 8 } else { 7 };
    for f in [1.0f32, 0.0, 60.0, 1800.0, 30.0, 0.0, 1.0, 37.0]
        .into_iter()
        .take(floats)
    {
        o.f32(f);
    }
    o.u8(0); // force_not_alpha
    o.i32(0); // sb_source
    o.u8(0); // prefer_shadow_volume
    o.f32(0.0); // shadow_offset
    o.u8(1); // animated
    // skeleton
    if knobs.no_skeleton {
        o.cstr(""); // no more skeleton fields after an empty name
    } else {
        o.cstr("Skel");
        o.u8(1); // is_discrete
        let bones = knobs
            .bones
            .unwrap_or(&[("bone_a", ""), ("bone_b", "bone_a")]);
        o.u32(u32_of(bones.len())); // bone_count
        for (index, (bone, parent)) in bones.iter().enumerate() {
            match knobs.long_bone_name {
                Some(len) if index == 0 => o.cstr(&"x".repeat(len)),
                _ => o.cstr(bone),
            }
            o.cstr(parent);
        }
        o.cstr(""); // pivots_name
    }
    o.u8(0); // map_type
    o.u32(0); // mass array: count 0
    o.f32(12.5); // mass
    o.f32(0.08); // inv_mass
    o.f32(12.5); // alt_mass
    o.f32(0.08); // inv_alt_mass
    // the LOD indices of the special LODs (memory, geometry, ...): 12 in version 53, 13 from 54
    for _ in 0..if knobs.version >= 54 { 13 } else { 12 } {
        o.u8(0xff);
    }
    o.u32(0); // min_shadow
    o.u8(1); // can_blend
    if knobs.unterminated_property_class {
        o.bytes(b"ClassName");
        return;
    }
    let (class, damage) = if knobs.empty_class_damage {
        ("", "")
    } else {
        ("ClassName", "DamageName")
    };
    o.cstr(class); // property_class
    o.cstr(damage); // property_damage
    o.u8(0); // property_frequent
    o.u32(0); // n
    if knobs.version >= 55 {
        o.u8(0); // unknown flag, from version 55
    }
}

fn animations(o: &mut Out, lods: usize, knobs: Knobs) {
    let mut hide = knobs.hide.unwrap_or_default();
    if knobs.no_skeleton {
        hide.bones = [-1, -1];
    }
    let classes = 1 + knobs.named_hides.map_or(1 + knobs.extra_hides, <[_]>::len);
    o.u32(u32_of(classes)); // class_count
    // the rotation
    o.u32(0);
    o.cstr("turn");
    o.cstr("door");
    for f in [0.0f32, 1.0, 0.0, 1.0] {
        o.f32(f); // min_phase, max_phase, min_value, max_value
    }
    o.u32(0); // source_address
    o.f32(0.0);
    o.f32(1.5);
    for at in 0..classes - 1 {
        let (name, source) = knobs
            .named_hides
            .and_then(|hides| hides.get(at))
            .map_or(("vanish", "hide"), |(name, source, _)| (*name, *source));
        o.u32(9);
        o.cstr(name);
        o.cstr(source);
        for f in [0.0f32, 1.0, hide.min_value, hide.max_value] {
            o.f32(f);
        }
        o.u32(hide.source_address);
        o.f32(hide.hide_value);
    }
    o.i32(i32::try_from(lods).unwrap_or(i32::MAX)); // res_count == lod_count
    for _ in 0..lods {
        // bones to animations: 2 bones; bone 0 has animation 0
        o.u32(2);
        o.u32(1);
        o.u32(0);
        o.u32(0);
    }
    for lod in 0..lods {
        // animations to bones: class 0 (rotation) has axis, the hides have not
        o.i32(if knobs.no_skeleton { -1 } else { 0 });
        if !knobs.no_skeleton {
            o.vec3([0.0; 3]);
            o.vec3([0.0, 1.0, 0.0]);
        }
        for at in 0..classes - 1 {
            o.i32(
                knobs
                    .named_hides
                    .and_then(|hides| hides.get(at))
                    .map_or(hide.bones[lod.min(1)], |(_, _, bone)| *bone),
            );
        }
    }
}

/// LOD 0 without proxies, textures, materials, selections and properties.
fn lod0_bare(o: &mut Out) {
    o.u32(0); // proxies
    o.u32(0); // items
    o.u32(0); // bone links
    common_head(o, 3);
    o.u32(0); // textures
    o.u32(0); // materials
    o.index_array(&[]);
    o.index_array(&[]);
    faces(o, 1);
    o.u32(0); // sections
    o.u32(0); // selections
    o.u32(0); // properties
    tail(o);
}

fn lod0(o: &mut Out, knobs: Knobs) {
    if knobs.bare {
        return lod0_bare(o);
    }
    o.u32(1); // proxy_count
    o.cstr("\\dz\\proxy\\thing.p3d");
    o.matrix();
    for v in [1, 0, -1, 0] {
        o.i32(v); // sequence_id, named_selection_index, bone_index, section_index
    }
    o.u32(0); // item_count
    o.u32(0); // bone_link_count
    common_head(o, 3);
    o.u32(2); // textures
    o.cstr("\\dz\\tex_a_co.paa");
    o.cstr("\\dz\\tex_b_co.paa");
    o.u32(if knobs.repeat_material { 2 } else { 1 }); // materials
    material(o, knobs);
    if knobs.repeat_material {
        material(o, knobs);
    }
    o.index_array(&[]); // edges
    o.index_array(&[]);
    faces(o, 1);
    // one section
    o.u32(1);
    for v in [0u32, 7, 0, 0, 0] {
        o.u32(v);
    }
    o.u16(0); // texture_index
    o.u32(0); // face_flags
    o.i32(0); // material_index
    o.u32(1); // stage_count
    o.f32(0.0);
    // one selection
    o.u32(1);
    o.cstr(if knobs.control_char_name {
        "bo\x1bdy"
    } else {
        "body"
    });
    o.index_array(&[0]);
    o.u32(0);
    o.u8(1); // is_sectional
    o.u32(1);
    o.i32(0);
    o.index_array(&[0, 1, 2]);
    o.u32(3);
    o.bytes(&[255, 255, 255]);
    // one property
    o.u32(1);
    o.cstr("class");
    o.cstr("house");
    tail(o);
}

fn material_head(o: &mut Out, knobs: Knobs, name: &str, pixel_shader: i32) {
    o.cstr(name);
    let version = knobs
        .material_version
        .unwrap_or(if knobs.version == 53 { 15 } else { 20 });
    o.u32(version);
    // colors and lighting values
    o.zeros(match version {
        15 => 136,
        16 => 152,
        _ => 200,
    });
    o.f32(10.0); // specular_power
    for v in [pixel_shader, 2, 3, 4] {
        o.i32(v); // pixel_shader, vertex_shader, main_light, fog_mode
    }
    o.cstr("\\dz\\surface.bisurf");
    o.u32(1); // render_flag_count
    o.u32(0); // render_flags
}

fn material_from(o: &mut Out, knobs: Knobs, spec: &MaterialSpec<'_>) {
    material_head(o, knobs, spec.name, spec.pixel_shader);
    o.u32(u32_of(spec.stages.len()));
    o.u32(u32_of(spec.transforms.len()));
    for (texture, id) in spec.stages {
        stage(o, texture, *id);
    }
    for (uv_source, matrix) in spec.transforms {
        o.u32(*uv_source);
        for value in matrix {
            o.f32(*value);
        }
    }
    stage(o, "", 0); // the dummy stage after the transforms
}

fn material(o: &mut Out, knobs: Knobs) {
    let name = if knobs.empty_material_name {
        ""
    } else {
        "\\dz\\mat.rvmat"
    };
    material_head(o, knobs, name, 1);
    o.u32(1); // stage_count
    o.u32(1); // transform_count
    stage(
        o,
        if knobs.repeat_texture {
            "\\dz\\tex_a_co.paa"
        } else {
            "\\dz\\stage_co.paa"
        },
        0,
    );
    o.u32(0); // uv_source
    o.matrix();
    stage(o, "", 0); // the dummy stage after the transforms
}

fn stage(o: &mut Out, texture: &str, id: u32) {
    o.u32(0); // render_flags
    o.cstr(texture);
    o.u32(id);
    o.u8(0); // use_world_env
}

fn common_head(o: &mut Out, vertex_count: u32) {
    o.u32(vertex_count);
    o.f32(1.0); // face_area
    o.u32(0);
    o.u32(0); // or_hints, and_hints
    o.vec3([-1.0; 3]);
    o.vec3([1.0; 3]);
    o.vec3([0.0; 3]);
    o.f32(2.0); // bradius
}

fn faces(o: &mut Out, count: u32) {
    o.u32(count);
    let bytes = count * 8; // per face: its vertex count + 1 u16, here with 3 indices
    o.u32(bytes);
    o.u16(0);
    for _ in 0..count {
        o.u8(3);
        for i in 0..3u16 {
            o.u16(i);
        }
    }
}

fn tail(o: &mut Out) {
    o.u32(0); // frame_count
    o.zeros(12); // icon_color, selected_color, special
    o.u8(0); // vertex_bone_ref_is_simple
    o.u32(0); // size_of_rest
}

fn lod1(o: &mut Out, knobs: Knobs) {
    o.u32(0); // proxies
    o.u32(0); // items
    o.u32(0); // bone links
    common_head(o, 4);
    o.u32(0); // textures
    o.u32(0); // materials
    o.index_array(&[]);
    o.index_array(&[]);
    faces(o, 2);
    o.u32(0); // sections
    if knobs.bare {
        o.u32(0); // selections
        o.u32(0); // properties
        return tail(o);
    }
    // one selection with big arrays
    o.u32(1);
    o.cstr("big");
    let big: Vec<u16> = (0..BIG_ARRAY).map(|i| u16_of(i % 4)).collect();
    if let Some(count) = knobs.huge_array {
        o.u32(count);
    } else if knobs.lzo_short {
        let mut raw = Vec::new();
        for v in big.iter().take(BIG_ARRAY / 2) {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        let stream = lzo1x::compress(&raw, lzo1x::CompressLevel::default());
        o.u32(u32_of(BIG_ARRAY));
        o.bytes(&stream);
    } else if knobs.lzo_overrun {
        // the declared count is smaller than the stream decompresses to
        let mut raw = Vec::new();
        for v in big.iter().chain(&big) {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        let stream = lzo1x::compress(&raw, lzo1x::CompressLevel::default());
        o.u32(u32_of(BIG_ARRAY));
        o.bytes(&stream);
    } else {
        o.index_array(&big);
    }
    o.u32(0);
    o.u8(0);
    o.u32(0);
    o.index_array(&big);
    o.u32(0);
    o.u32(0); // properties
    tail(o);
}

/// The synthetic model with the knobs applied.
pub fn build(knobs: Knobs) -> Vec<u8> {
    build_parts(knobs).0
}

/// The model and the offset of its first LOD (the end of the header).
pub fn build_parts(knobs: Knobs) -> (Vec<u8>, usize) {
    if let Some(n) = knobs.repeat_lod0_to_eof {
        return build_repeated(knobs, n);
    }
    let mut o = Out::default();
    o.bytes(b"ODOL");
    o.u32(knobs.header_version.unwrap_or(knobs.version));
    o.u32(knobs.lod_count.unwrap_or(2));
    o.f32(1.0);
    o.f32(1.0e13);
    model_info(&mut o, knobs);
    if knobs.unterminated_property_class {
        let n = o.pos();
        return (o.0, n);
    }
    if knobs.bare {
        o.u8(0); // has_animations
    } else {
        o.u8(1); // has_animations
        animations(&mut o, 2, knobs);
    }
    let starts = o.pos();
    o.zeros(16); // lod_start x2, lod_end x2
    o.u8(0);
    o.u8(0); // use_default
    let start0 = o.pos();
    lod0(&mut o, knobs);
    let end0 = o.pos();
    lod1(&mut o, knobs);
    let end1 = o.pos();
    let patch = |o: &mut Out, at: usize, v: usize| o.patch_u32(at, u32_of(v));
    patch(&mut o, starts, start0);
    patch(
        &mut o,
        starts + 4,
        knobs.lod1_start.map_or(end0, |v| v as usize),
    );
    patch(&mut o, starts + 8, end0);
    patch(&mut o, starts + 12, end1);
    (o.0, start0)
}

/// `n` copies of LOD 0, back to back, every one declaring `end` = the end of the file.
fn build_repeated(knobs: Knobs, n: usize) -> (Vec<u8>, usize) {
    let mut lod = Out::default();
    lod0(&mut lod, knobs);
    let mut o = Out::default();
    o.bytes(b"ODOL");
    o.u32(knobs.header_version.unwrap_or(knobs.version));
    o.u32(u32_of(n));
    for _ in 0..n {
        o.f32(1.0);
    }
    model_info(&mut o, knobs);
    o.u8(1); // has_animations
    animations(&mut o, n, knobs);
    let starts = o.pos();
    o.zeros(8 * n);
    o.u8(0);
    o.u8(0); // use_default
    let first = o.pos();
    for _ in 0..n {
        o.bytes(&lod.0);
    }
    let eof = u32_of(o.pos());
    for i in 0..n {
        let start = u32_of(first + i * lod.0.len());
        o.patch_u32(starts + 4 * i, start);
        o.patch_u32(starts + 4 * n + 4 * i, eof);
    }
    (o.0, first)
}

/// The geometry of one LOD of [`build_mesh`]: the values a test writes, and reads back.
#[derive(Clone, Copy, Default)]
pub struct Mesh<'a> {
    /// Positions, in file order.
    pub positions: &'a [[f32; 3]],
    /// Normals, one per position.
    pub normals: &'a [[f32; 3]],
    /// The coordinates of UV set 0, one per position.
    pub uvs: &'a [[f32; 2]],
    /// The faces, as vertex indices: 3 or 4 each.
    pub faces: &'a [&'a [u16]],
    /// The sections as `(face_start, face_end, texture_index, material_index)`, in the LOD's face units.
    pub sections: &'a [(u32, u32, i16, i32)],
    /// The named selections: a name and the vertex indices it holds.
    pub selections: &'a [(&'a str, &'a [u16])],
    /// The face list of the selection of this name, as face indices; a selection without an entry has none.
    pub selection_faces: &'a [(&'a str, &'a [u16])],
    /// A proxy: its 12 matrix values (orientation, then position) and its named selection index.
    pub proxy: Option<([f32; 12], i32)>,
    /// The model of the proxy; `None` writes `\dz\proxy\thing.p3d`.
    pub proxy_model: Option<&'a str>,
    /// Writes the proxy this many more times.
    pub extra_proxies: usize,
    /// Writes this as the count of the position table instead of the number of positions.
    pub position_count: Option<u32>,
    /// Writes UV set 0 as a filled array: this count and one value for all.
    pub filled_uvs: Option<u32>,
    /// Writes the normals as a filled array: this count and one value for all.
    pub filled_normals: Option<u32>,
    /// The named properties of the LOD; `None` writes the one property `class` = `house`.
    pub properties: Option<&'a [(&'a str, &'a str)]>,
    /// The coordinates of UV set 1, one per position; `None` writes one UV set.
    pub second_uvs: Option<&'a [[f32; 2]]>,
    /// Writes UV set 1 as a filled array: this count and one value for all.
    pub filled_second_uvs: Option<u32>,
    /// Writes this as the count of UV sets.
    pub uv_set_count: Option<u32>,
    /// The materials of the LOD; `None` writes the standard material.
    pub materials: Option<&'a [MaterialSpec<'a>]>,
    /// The texture paths of the LOD; `None` writes `\dz\tex_a_co.paa` and `\dz\tex_b_co.paa`.
    pub textures: Option<&'a [&'a str]>,
}

/// A material with the stages and transforms a test gives.
#[derive(Clone, Copy, Default)]
pub struct MaterialSpec<'a> {
    pub name: &'a str,
    pub pixel_shader: i32,
    /// `(texture, stage id)`: the id is the index of the transform.
    pub stages: &'a [(&'a str, u32)],
    /// `(uv source, matrix)`: aside, up, dir, pos.
    pub transforms: &'a [(u32, [f32; 12])],
}

/// The values of an identity UV transform.
pub const IDENTITY_UV: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

/// A UV coordinate as version 56 stores it: an `i16` over the set's range.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is rounded and clamped into the i16 range first"
)]
fn quantize_uv(value: f32, min: f32, max: f32) -> i16 {
    let range = max - min;
    let step = if range > 0.0 {
        (value - min) / range
    } else {
        0.0
    };
    (step
        .mul_add(65_534.0, -32_767.0)
        .round()
        .clamp(-32_768.0, 32_767.0)) as i16
}

/// A normal as version 56 stores it: three signed 10-bit values of 1/511 each, low bits first.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is rounded and clamped into the 10-bit range first"
)]
fn pack_normal(normal: [f32; 3]) -> i32 {
    let mut packed = 0i32;
    for (index, channel) in normal.iter().enumerate() {
        let raw = (channel * 511.0).round().clamp(-512.0, 511.0) as i32;
        packed |= (raw & 1023) << (10 * index);
    }
    packed
}

/// The smallest and the largest of the u values and of the v values, as the UV set header stores them.
fn uv_bounds(uvs: &[[f32; 2]]) -> ([f32; 2], [f32; 2]) {
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for uv in uvs {
        for (axis, value) in uv.iter().enumerate() {
            min[axis] = min[axis].min(*value);
            max[axis] = max[axis].max(*value);
        }
    }
    if uvs.is_empty() {
        return ([0.0; 2], [0.0; 2]);
    }
    (min, max)
}

/// Everything after the named properties of a LOD: the key frames, the flags, the clip flags, the
/// UV sets and the two vertex tables this reader decodes.
fn vertex_tables(o: &mut Out, mesh: &Mesh<'_>) {
    o.u32(0); // frame count
    o.zeros(12); // icon color, selected color, special
    o.u8(0); // vertex_bone_ref_is_simple
    o.u32(0); // size of the rest
    // clip flags: a condensed array, here the same value for every vertex
    o.u32(u32_of(mesh.positions.len()));
    o.u8(1); // default fill
    o.u32(0);
    uv_set(o, mesh.uvs, mesh.filled_uvs);
    let second = mesh.second_uvs.is_some() || mesh.filled_second_uvs.is_some();
    o.u32(mesh.uv_set_count.unwrap_or(if second { 2 } else { 1 }));
    if second {
        uv_set(o, mesh.second_uvs.unwrap_or(&[]), mesh.filled_second_uvs);
    }
    // positions
    o.u32(mesh.position_count.unwrap_or(u32_of(mesh.positions.len())));
    let mut raw = Vec::new();
    for position in mesh.positions {
        raw.extend_from_slice(&position[0].to_le_bytes());
        raw.extend_from_slice(&position[1].to_le_bytes());
        raw.extend_from_slice(&position[2].to_le_bytes());
    }
    o.compressed(&raw);
    // normals: a condensed array of packed values
    if let Some(count) = mesh.filled_normals {
        o.u32(count);
        o.u8(1); // default fill: one value for all
        o.u32(0);
        return;
    }
    o.u32(u32_of(mesh.normals.len()));
    o.u8(0); // no default fill
    let mut raw = Vec::new();
    for normal in mesh.normals {
        raw.extend_from_slice(&pack_normal(*normal).to_le_bytes());
    }
    o.compressed(&raw);
}

fn uv_set(o: &mut Out, uvs: &[[f32; 2]], filled: Option<u32>) {
    let (min, max) = uv_bounds(uvs);
    for v in [min[0], min[1], max[0], max[1]] {
        o.f32(v);
    }
    if let Some(count) = filled {
        o.u32(count);
        o.u8(1); // default fill: one value for all
        o.u32(0);
    } else {
        o.u32(u32_of(uvs.len()));
        o.u8(0); // no default fill: the coordinates follow
        let mut raw = Vec::new();
        for uv in uvs {
            raw.extend_from_slice(&quantize_uv(uv[0], min[0], max[0]).to_le_bytes());
            raw.extend_from_slice(&quantize_uv(uv[1], min[1], max[1]).to_le_bytes());
        }
        o.compressed(&raw);
    }
}

fn write_faces(o: &mut Out, faces: &[&[u16]]) {
    o.u32(u32_of(faces.len()));
    // every face is counted as a u16 corner count plus its indices
    let units: usize = faces.iter().map(|face| 2 + 2 * face.len()).sum();
    o.u32(u32_of(units));
    o.u16(0);
    for face in faces {
        o.u8(u8::try_from(face.len()).unwrap_or(u8::MAX));
        for index in *face {
            o.u16(*index);
        }
    }
}

/// One LOD of [`build_mesh`], with `textures` texture paths and `materials` materials.
fn lod_from_mesh(o: &mut Out, mesh: &Mesh<'_>, textures: usize, materials: usize, knobs: Knobs) {
    match mesh.proxy {
        None => o.u32(0),
        Some((matrix, selection)) => {
            let copies = 1 + mesh.extra_proxies;
            o.u32(u32_of(copies));
            for _ in 0..copies {
                o.cstr(mesh.proxy_model.unwrap_or("\\dz\\proxy\\thing.p3d"));
                for value in matrix {
                    o.f32(value);
                }
                o.i32(0); // sequence id
                o.i32(selection);
                o.i32(0); // bone
                o.i32(0); // section
            }
        }
    }
    o.u32(0); // item count
    o.u32(0); // bone link count
    common_head(
        o,
        mesh.position_count.unwrap_or(u32_of(mesh.positions.len())),
    );
    let standard: &[&str] = &["\\dz\\tex_a_co.paa", "\\dz\\tex_b_co.paa"];
    let paths = match mesh.textures {
        Some(paths) if textures > 0 => paths,
        _ => &standard[..textures.min(standard.len())],
    };
    o.u32(u32_of(paths.len()));
    for texture in paths {
        o.cstr(texture);
    }
    match mesh.materials {
        Some(specs) if materials > 0 => {
            o.u32(u32_of(specs.len()));
            for spec in specs {
                material_from(o, knobs, spec);
            }
        }
        _ => {
            o.u32(u32_of(materials));
            if materials > 0 {
                material(o, knobs);
            }
        }
    }
    o.index_array(&[]); // edges
    o.index_array(&[]);
    write_faces(o, mesh.faces);
    o.u32(u32_of(mesh.sections.len()));
    for (face_start, face_end, texture, material_index) in mesh.sections {
        o.u32(*face_start);
        o.u32(*face_end);
        o.u32(0); // minimum bone
        o.u32(0); // bone count
        o.u32(0); // point user value
        o.u16(u16::try_from(*texture).unwrap_or(u16::MAX));
        o.u32(0); // face flags
        o.i32(*material_index);
        if *material_index == -1 {
            o.cstr(""); // the embedded material of an engine LOD
        }
        o.u32(0); // stage areas
    }
    o.u32(u32_of(mesh.selections.len()));
    for (name, vertices) in mesh.selections {
        o.cstr(name);
        let faces = mesh.selection_faces.iter().find(|(owner, _)| owner == name);
        o.index_array(faces.map_or(&[][..], |(_, faces)| faces));
        o.u32(0);
        o.u8(0); // is sectional
        o.index_array(&[]); // sections
        o.index_array(vertices);
        o.u32(0); // weights
    }
    named_properties(o, mesh.properties);
    vertex_tables(o, mesh);
}

/// The named properties of a LOD: the ones `properties` names, or the one property of the standard model.
fn named_properties(o: &mut Out, properties: Option<&[(&str, &str)]>) {
    match properties {
        None => {
            o.u32(1); // one property
            o.cstr("class");
            o.cstr("house");
        }
        Some(properties) => {
            o.u32(u32_of(properties.len()));
            for (name, value) in properties {
                o.cstr(name);
                o.cstr(value);
            }
        }
    }
}

/// A two-LOD model (resolutions 1 and 10¹³) with the geometry of `lod0` and `lod1`.
///
/// The first LOD has two textures and one material, so a section can name them; the second has none.
pub fn build_mesh(lod0: &Mesh<'_>, lod1: &Mesh<'_>) -> Vec<u8> {
    build_mesh_with(Knobs::default(), lod0, lod1)
}

/// [`build_mesh`] with the version, the model info, the animations and the material of `knobs`.
pub fn build_mesh_with(knobs: Knobs, lod0: &Mesh<'_>, lod1: &Mesh<'_>) -> Vec<u8> {
    let mut o = Out::default();
    o.bytes(b"ODOL");
    o.u32(knobs.header_version.unwrap_or(knobs.version));
    o.u32(2);
    o.f32(1.0);
    o.f32(1.0e13);
    model_info(&mut o, knobs);
    o.u8(1); // has_animations
    animations(&mut o, 2, knobs);
    let starts = o.pos();
    o.zeros(16); // lod_start x2, lod_end x2
    o.u8(1);
    o.u8(1); // use_default
    let start0 = o.pos();
    lod_from_mesh(&mut o, lod0, 2, 1, knobs);
    let end0 = o.pos();
    lod_from_mesh(&mut o, lod1, 0, 0, knobs);
    let end1 = o.pos();
    o.patch_u32(starts, u32_of(start0));
    o.patch_u32(starts + 4, u32_of(end0));
    o.patch_u32(starts + 8, u32_of(end0));
    o.patch_u32(starts + 12, u32_of(end1));
    o.0
}

/// A model whose LODs are the `(resolution, mesh)` pairs given, in that order, without textures and
/// materials.
pub fn build_lods(lods: &[(f32, Mesh<'_>)]) -> Vec<u8> {
    build_lods_with(Knobs::default(), lods)
}

/// [`build_lods`] with the version, the model info and the animations of `knobs`.
pub fn build_lods_with(knobs: Knobs, lods: &[(f32, Mesh<'_>)]) -> Vec<u8> {
    let mut o = Out::default();
    o.bytes(b"ODOL");
    o.u32(knobs.header_version.unwrap_or(knobs.version));
    o.u32(u32_of(lods.len()));
    for (resolution, _) in lods {
        o.f32(*resolution);
    }
    model_info(&mut o, knobs);
    o.u8(1); // has_animations
    animations(&mut o, lods.len(), knobs);
    let table = o.pos();
    o.zeros(8 * lods.len()); // lod_start, then lod_end
    o.u8(0);
    o.u8(0); // use_default
    let mut starts = Vec::new();
    for (_, mesh) in lods {
        starts.push(o.pos());
        lod_from_mesh(&mut o, mesh, 0, 0, knobs);
    }
    for (index, start) in starts.iter().enumerate() {
        o.patch_u32(table + 4 * index, u32_of(*start));
        let end = starts.get(index + 1).copied().unwrap_or(o.pos());
        o.patch_u32(table + 4 * lods.len() + 4 * index, u32_of(end));
    }
    o.0
}
