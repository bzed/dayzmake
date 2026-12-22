//! Reading a synthetic ODOL model of versions 53 to 56, and hostile variants of it.

#[cfg(test)]
#[path = "support/odol_builder.rs"]
mod odol_builder;

use std::collections::BTreeSet;
use std::io::Cursor;

use dayzmake_core::odol::{MeshLods, Odol, ReadOptions};
use odol_builder::{HideAnimation, Knobs, build, build_parts};

fn read(bytes: &[u8]) -> Result<Odol, std::io::Error> {
    Odol::read(&mut Cursor::new(bytes))
}

#[test]
fn reads_every_field_of_a_synthetic_model() {
    let model = read(&build(Knobs::default())).unwrap();
    assert_eq!(model.version, 56);
    assert_eq!(model.property_class, "ClassName");
    assert_eq!(model.property_damage, "DamageName");
    assert_eq!(model.skeleton_name, "Skel");
    let bone_count: u32 = model.bone_count;
    assert_eq!(bone_count, 2);
    assert!((model.mass - 12.5).abs() < 1e-6);
    assert_eq!(model.bbox_min, [-1.0, -2.0, -3.0]);
    assert_eq!(model.bbox_max, [1.0, 2.0, 3.0]);

    let animations: Vec<_> = model
        .animations
        .iter()
        .map(|a| (a.kind, a.name.as_str(), a.source.as_str()))
        .collect();
    assert_eq!(animations, [(0, "turn", "door"), (9, "vanish", "hide")]);

    assert_eq!(model.lods.len(), 2);
    let a = &model.lods[0];
    assert!((a.resolution - 1.0).abs() < 1e-6);
    assert_eq!(a.name(), "Resolution 1");
    assert_eq!(a.vertex_count, 3);
    assert_eq!(a.face_count, 1);
    assert_eq!(a.textures, ["\\dz\\tex_a_co.paa", "\\dz\\tex_b_co.paa"]);
    assert_eq!(a.materials.len(), 1);
    assert_eq!(a.materials[0].name, "\\dz\\mat.rvmat");
    assert_eq!(a.materials[0].textures, ["\\dz\\stage_co.paa"]);
    assert_eq!(a.proxies, ["\\dz\\proxy\\thing.p3d"]);
    assert_eq!(a.selections, ["body"]);
    assert_eq!(a.properties, [("class".to_string(), "house".to_string())]);

    let b = &model.lods[1];
    assert_eq!(b.name(), "Geometry");
    assert_eq!(b.vertex_count, 4);
    assert_eq!(b.face_count, 2);
    assert_eq!(b.selections, ["big"]);
    assert!(b.textures.is_empty() && b.proxies.is_empty() && b.properties.is_empty());
}

#[test]
fn other_versions_are_refused() {
    for version in [49, 52, 57] {
        let mut bytes = build(Knobs::default());
        bytes[4] = version;
        let message = read(&bytes).unwrap_err().to_string();
        let want = format!("ODOL version {version} is not supported, only 53 to 56");
        assert!(message.contains(&want), "{message}");
    }
}

#[test]
fn supports_names_the_versions_that_are_read() {
    for version in [0, 49, 52, 57, 58, u32::MAX] {
        assert!(!Odol::supports(version), "version {version}");
    }
    for version in 53..=56 {
        assert!(Odol::supports(version), "version {version}");
    }
}

#[test]
fn every_truncation_of_an_old_version_is_an_error_or_ok() {
    let meshes = ReadOptions::new().meshes(MeshLods::All);
    for version in [53, 54, 55] {
        let bytes = build(Knobs {
            version,
            ..Knobs::default()
        });
        assert!(read(&bytes).is_ok(), "version {version}");
        for len in 0..bytes.len() {
            let _ = read(&bytes[..len]);
            let _ = Odol::read_with(&mut Cursor::new(&bytes[..len]), &meshes);
        }
    }
}

/// A version 56 header over a version 54 body shifts the fields after the 7 floats by 4 bytes. Without a skeleton
/// the reader then finds an empty skeleton name in the zeros of the mass array count, and takes the mass 12.5
/// (0x41480000) as that count, which is above every limit.
#[test]
fn a_mislabelled_version_is_an_error() {
    let body = Knobs {
        version: 54,
        no_skeleton: true,
        ..Knobs::default()
    };
    assert!(read(&build(body)).is_ok());
    let message = read(&build(Knobs {
        header_version: Some(56),
        ..body
    }))
    .unwrap_err()
    .to_string();
    assert!(
        message.contains("model info") && message.contains("too large"),
        "{message}"
    );
}

/// The standard model of version 53 with materials of `material_version`.
fn v53_with_material(material_version: u32) -> Result<Odol, std::io::Error> {
    read(&build(Knobs {
        version: 53,
        material_version: Some(material_version),
        ..Knobs::default()
    }))
}

#[test]
fn material_versions_15_and_16_read() {
    for material_version in [15, 16] {
        let model = v53_with_material(material_version).unwrap();
        let lod = &model.lods[0];
        assert_eq!(lod.materials[0].name, "\\dz\\mat.rvmat");
        assert_eq!(lod.materials[0].textures, ["\\dz\\stage_co.paa"]);
        assert_eq!(lod.selections, ["body"]);
    }
    let message = v53_with_material(17).unwrap_err().to_string();
    assert!(
        message.contains("mat.rvmat\" has version 17, only 15, 16 and 20 are supported"),
        "{message}"
    );
}

#[test]
fn a_file_that_is_not_odol_is_refused() {
    let message = read(b"MLOD\x38\0\0\0").unwrap_err().to_string();
    assert!(message.contains("not an ODOL model"), "{message}");
    assert!(read(b"").is_err());
}

#[test]
fn every_truncated_header_is_an_error() {
    let (bytes, header) = build_parts(Knobs::default());
    for len in 0..=header {
        assert!(read(&bytes[..len]).is_err(), "prefix of {len} bytes");
    }
}

#[test]
fn every_truncation_is_an_error_or_ok_never_a_panic() {
    let bytes = build(Knobs::default());
    for len in 0..bytes.len() {
        let _ = read(&bytes[..len]);
    }
}

#[test]
fn a_huge_lod_count_is_an_error() {
    let bytes = build(Knobs {
        lod_count: Some(0xFFFF_FFFF),
        ..Knobs::default()
    });
    let message = read(&bytes).unwrap_err().to_string();
    assert!(message.contains("too many LODs"), "{message}");
}

#[test]
fn a_lod_start_past_the_end_is_an_error() {
    let bytes = build(Knobs {
        lod1_start: Some(0x00FF_FFFF),
        ..Knobs::default()
    });
    let message = read(&bytes).unwrap_err().to_string();
    assert!(
        message.contains("LOD 1") && message.contains("past the end"),
        "{message}"
    );
}

#[test]
fn an_array_count_beyond_the_limits_is_an_error_without_allocating() {
    for count in [0x7FFF_FFFF, 0xFFFF_FFFF, 0x0200_0000] {
        let bytes = build(Knobs {
            huge_array: Some(count),
            ..Knobs::default()
        });
        let message = read(&bytes).unwrap_err().to_string();
        assert!(message.contains("LOD 1"), "{count:#x}: {message}");
    }
}

#[test]
fn an_unknown_material_version_is_named() {
    let mut bytes = build(Knobs::default());
    let name = b"\\dz\\mat.rvmat\0";
    let at = bytes.windows(name.len()).position(|w| w == name).unwrap() + name.len();
    bytes[at] = 11;
    let message = read(&bytes).unwrap_err().to_string();
    assert!(message.contains("version 11"), "{message}");
}

#[test]
fn a_string_without_nul_is_an_error() {
    let bytes = build(Knobs {
        unterminated_property_class: true,
        ..Knobs::default()
    });
    let message = read(&bytes).unwrap_err().to_string();
    assert!(message.contains("string without end"), "{message}");
}

#[test]
fn an_lzo_stream_that_overruns_its_declared_size_is_an_error() {
    let bytes = build(Knobs {
        lzo_overrun: true,
        ..Knobs::default()
    });
    let message = read(&bytes).unwrap_err().to_string();
    assert!(
        message.contains("LOD 1") && message.contains("LZO"),
        "{message}"
    );
}

#[test]
fn an_lzo_stream_that_ends_before_the_declared_size_is_an_error() {
    let bytes = build(Knobs {
        lzo_short: true,
        ..Knobs::default()
    });
    let message = read(&bytes).unwrap_err().to_string();
    assert!(message.contains("LOD 1"), "{message}");
}

#[test]
fn lods_that_share_data_are_refused() {
    // Both LODs start at the same offset: reading that data twice is what lets a small file cost a lot of work.
    let (_, first) = build_parts(Knobs::default());
    let bytes = build(Knobs {
        lod1_start: Some(u32::try_from(first).unwrap()),
        ..Knobs::default()
    });
    let message = read(&bytes).unwrap_err().to_string();
    assert!(
        message.contains("inside the data of the LOD before it"),
        "{message}"
    );
}

/// A reader that counts the bytes handed out.
struct Counting<'a> {
    inner: Cursor<&'a [u8]>,
    read: u64,
}

impl std::io::Read for Counting<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        Ok(n)
    }
}

impl std::io::Seek for Counting<'_> {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[test]
fn lods_that_all_declare_the_end_of_the_file_are_read_in_linear_time() {
    // Every LOD declares `end` = EOF; each one must still only be read up to the start of the next, or
    // N LODs cost N times the file.
    let bytes = build(Knobs {
        repeat_lod0_to_eof: Some(300),
        ..Knobs::default()
    });
    let mut input = Counting {
        inner: Cursor::new(&bytes),
        read: 0,
    };
    let model = Odol::read(&mut input).unwrap();
    assert_eq!(model.lods.len(), 300);
    let len = bytes.len() as u64;
    assert!(
        input.read <= len + len / 4,
        "read {} bytes of a {len} byte file",
        input.read
    );
}

/// A gate with a handle on it; the parent name differs in case from the bone.
const GATE: &[(&str, &str)] = &[("Gate", ""), ("Handle", "gate")];

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(ToString::to_string).collect()
}

/// The model with the skeleton `GATE` and `hide` on its first bone.
#[expect(clippy::unwrap_used, reason = "a test helper")]
fn gate(hide: HideAnimation) -> Odol {
    read(&build(Knobs {
        bones: Some(GATE),
        hide: Some(HideAnimation {
            bones: [0, 0],
            ..hide
        }),
        ..Knobs::default()
    }))
    .unwrap()
}

/// Whether `hide` hides the gate when its source has the value `v`.
fn hidden(hide: HideAnimation, v: f32) -> bool {
    !gate(hide).hidden_selections(&|_| v).is_empty()
}

#[test]
fn auto_center_is_the_first_flag() {
    let model = read(&build(Knobs {
        no_auto_center: true,
        ..Knobs::default()
    }))
    .unwrap();
    assert!(!model.auto_center);
}

#[test]
fn reads_the_centre_the_visual_box_and_the_bones() {
    let model = read(&build(Knobs {
        centre: Some([0.0, 0.18, 0.0]),
        visual_box: Some(([-4.0, -5.0, -6.0], [4.0, 5.0, 6.0])),
        bones: Some(GATE),
        ..Knobs::default()
    }))
    .unwrap();
    assert_eq!(model.bounding_center, [0.0, 0.18, 0.0]);
    assert!(model.auto_center);
    assert_eq!(model.visual_min, [-4.0, -5.0, -6.0]);
    assert_eq!(model.visual_max, [4.0, 5.0, 6.0]);
    assert_eq!(model.bbox_min, [-1.0, -2.0, -3.0]);
    let bones: Vec<_> = model
        .bones
        .iter()
        .map(|b| (b.name.as_str(), b.parent.as_str()))
        .collect();
    assert_eq!(bones, GATE);
    assert_eq!(model.bone_count, 2);
}

#[test]
fn reads_the_fields_of_a_hide_animation() {
    let model = gate(HideAnimation {
        min_value: -1.0,
        max_value: 2.0,
        source_address: 2,
        hide_value: 0.5,
        ..HideAnimation::default()
    });
    assert_eq!(model.hides.len(), 1);
    let hide = &model.hides[0];
    assert_eq!(hide.animation, 1);
    assert_eq!(model.animations[hide.animation].name, "vanish");
    assert_eq!(hide.bones, ["gate"]);
    assert_eq!(
        [
            hide.min_phase,
            hide.max_phase,
            hide.min_value,
            hide.max_value,
            hide.hide_value
        ],
        [0.0, 1.0, -1.0, 2.0, 0.5]
    );
    assert_eq!(hide.source_address, 2);
}

#[test]
fn the_bones_of_a_hide_are_those_of_all_lods_sorted() {
    let bones = |bones| {
        read(&build(Knobs {
            hide: Some(HideAnimation {
                bones,
                ..HideAnimation::default()
            }),
            ..Knobs::default()
        }))
        .unwrap()
        .hides
        .remove(0)
        .bones
    };
    assert_eq!(bones([1, 0]), ["bone_a", "bone_b"]);
    assert_eq!(bones([1, 1]), ["bone_b"]);
    assert_eq!(bones([-1, 0]), ["bone_a"]);
    assert_eq!(bones([-1, -1]), Vec::<String>::new());
}

#[test]
fn the_bones_of_a_hide_with_names_that_differ_in_case_are_listed_once() {
    let names = |bones| {
        read(&build(Knobs {
            bones: Some(&[("Zed", ""), ("abc", ""), ("zed", "")]),
            hide: Some(HideAnimation {
                bones,
                ..HideAnimation::default()
            }),
            ..Knobs::default()
        }))
        .unwrap()
        .hides
        .remove(0)
        .bones
    };
    assert_eq!(names([0, 2]), ["zed"]);
    assert_eq!(names([0, 1]), ["abc", "zed"]);
}

#[test]
fn a_hide_bone_outside_the_skeleton_is_an_error() {
    let bytes = build(Knobs {
        hide: Some(HideAnimation {
            bones: [0, 2],
            ..HideAnimation::default()
        }),
        ..Knobs::default()
    });
    let message = read(&bytes).unwrap_err().to_string();
    assert!(message.contains("bone 2"), "{message}");
}

#[test]
fn hide_bone_names_without_limit_are_an_error() {
    // 1,101 hides of one bone with a name of 64,000 bytes would copy 70 MB of names.
    let bytes = build(Knobs {
        long_bone_name: Some(64_000),
        extra_hides: 1100,
        hide: Some(HideAnimation {
            bones: [0, 0],
            ..HideAnimation::default()
        }),
        ..Knobs::default()
    });
    let message = read(&bytes).unwrap_err().to_string();
    assert!(message.contains("bone names"), "{message}");
}

#[test]
fn a_hide_animation_hides_its_bone_and_the_children() {
    let model = gate(HideAnimation {
        hide_value: 0.5,
        ..HideAnimation::default()
    });
    let at = |v: f32| model.hidden_selections(&|source| if source == "hide" { v } else { 0.0 });
    assert_eq!(at(1.0), set(&["gate", "handle"]));
    assert_eq!(at(0.0), set(&[]));
}

#[test]
fn hide_limits_loop_and_mirror() {
    let with = |min_value, max_value, source_address, hide_value| HideAnimation {
        min_value,
        max_value,
        source_address,
        hide_value,
        ..HideAnimation::default()
    };
    let mirror = with(-1.0, 0.0, 2, 0.5);
    assert!(hidden(mirror, 0.0));
    assert!(!hidden(mirror, 1.0));
    let repeat = with(0.0, 1.0, 1, 0.5);
    assert!(!hidden(repeat, 1.25));
    assert!(hidden(repeat, 1.75));
    assert!(hidden(repeat, 1.0), "the limit itself is not outside");
    for address in 0..=2 {
        assert!(!hidden(with(0.0, 1.0, address, 0.5), f32::NAN));
        assert!(!hidden(with(f32::NAN, 1.0, address, 0.5), 1.0));
    }
}

#[test]
fn a_hide_with_reversed_or_equal_limits_has_the_phase_zero() {
    let with = |min_value, max_value, source_address, hide_value| HideAnimation {
        min_value,
        max_value,
        source_address,
        hide_value,
        ..HideAnimation::default()
    };
    for (min, max) in [(1.0, 0.0), (1.0, 1.0)] {
        for address in 0..=2 {
            for v in [-7.0, 0.0, 0.5, 1.0, 7.0] {
                assert!(
                    !hidden(with(min, max, address, 0.01), v),
                    "{min}..{max} {v}"
                );
                // only a `hide_value` of 0 or less hides
                assert!(hidden(with(min, max, address, 0.0), v), "{min}..{max} {v}");
            }
            assert!(!hidden(with(min, max, address, 0.0), f32::NAN));
        }
    }
}

#[test]
fn a_bone_cycle_ends() {
    let model = read(&build(Knobs {
        bones: Some(&[("a", "b"), ("b", "a")]),
        hide: Some(HideAnimation {
            bones: [0, 0],
            ..HideAnimation::default()
        }),
        ..Knobs::default()
    }))
    .unwrap();
    assert_eq!(model.hidden_selections(&|_| 1.0), set(&["a", "b"]));
}

#[test]
fn a_centre_that_is_not_finite_is_an_error() {
    let centre = Knobs {
        centre: Some([0.0, f32::NAN, 0.0]),
        ..Knobs::default()
    };
    assert!(read(&build(centre)).is_err());
    let visual = Knobs {
        visual_box: Some(([0.0; 3], [f32::INFINITY, 0.0, 0.0])),
        ..Knobs::default()
    };
    assert!(read(&build(visual)).is_err());
}
