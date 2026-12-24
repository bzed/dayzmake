//! MLOD reading/writing and the model-related CLI commands. None of this needs DayZ Tools or Proton.
use std::path::{Path, PathBuf};
use std::process::Command;

use dayzmake_core::p3d::{Face, LOD, P3D, Point, Tagg, Vertex};

#[cfg(test)]
#[path = "../crates/dayzmake-core/tests/support/odol_builder.rs"]
mod odol_builder;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mlod/small.p3d")
}

#[expect(clippy::unwrap_used, reason = "test helper")]
fn dayzmake(args: &[&str], cwd: &Path) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_dayzmake"))
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn mlod_round_trips_byte_for_byte() {
    let original = std::fs::read(fixture()).unwrap();
    let p3d = P3D::read(&mut &original[..]).unwrap();

    // repeated tags must all survive, in order
    let names: Vec<&str> = p3d.lods[0].taggs.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names.iter().filter(|n| **n == "#Property#").count(), 2);
    assert_eq!(names.iter().filter(|n| **n == "#UVSet#").count(), 2);
    // the unused 4th vertex of a triangle is kept
    assert_eq!(
        p3d.lods[0].faces[0]
            .spare_vertex
            .as_ref()
            .unwrap()
            .point_index,
        7
    );

    let mut written = Vec::new();
    p3d.write(&mut written).unwrap();
    assert!(written == original, "MLOD round trip changed the file");
}

/// Set `DAYZMAKE_P3D_CORPUS` to a folder of real models to check them all.
#[test]
#[ignore = "set DAYZMAKE_P3D_CORPUS to a folder of real models"]
#[expect(clippy::print_stderr, reason = "skip notice")]
fn real_models_round_trip() {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir)
            .unwrap()
            .filter_map(std::result::Result::ok)
        {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("p3d")) {
                out.push(p);
            }
        }
    }
    let dir = if let Some(d) = std::env::var_os("DAYZMAKE_P3D_CORPUS") {
        PathBuf::from(d)
    } else {
        eprintln!("skipped: set DAYZMAKE_P3D_CORPUS");
        return;
    };
    let mut files = Vec::new();
    walk(&dir, &mut files);
    let mut checked = 0;
    for f in files {
        let data = std::fs::read(&f).unwrap();
        if !data.starts_with(b"MLOD") {
            continue;
        }
        let p3d = P3D::read(&mut &data[..]).unwrap_or_else(|e| panic!("{}: {}", f.display(), e));
        let mut out = Vec::new();
        p3d.write(&mut out).unwrap();
        assert!(out == data, "{} does not round-trip", f.display());
        checked += 1;
    }
    eprintln!("{checked} models round-trip");
}

#[test]
fn damaged_models_are_errors_not_panics() {
    let original = std::fs::read(fixture()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    // every truncation, and a few corruptions of the counts
    for len in (0..original.len()).step_by(37).chain([original.len() - 1]) {
        std::fs::write(dir.path().join("m.p3d"), &original[..len]).unwrap();
        let (code, _, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
        assert_ne!(code, 101, "panic at length {len}: {err}");
    }
    for at in [8, 12, 16, 20, 24, 28, 32, 36, 40] {
        let mut bad = original.clone();
        bad[at..at + 4].copy_from_slice(&[0xff; 4]);
        std::fs::write(dir.path().join("m.p3d"), &bad).unwrap();
        let (code, _, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
        assert_ne!(code, 101, "panic with 0xff at {at}: {err}");
    }
}

#[test]
fn inspect_mlod() {
    let (code, out, err) = dayzmake(&["inspect", fixture().to_str().unwrap()], Path::new("."));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("MLOD"), "{}", out);
    assert!(out.contains("Version: 257"), "{}", out);
    assert!(out.contains("LODs:    2"), "{}", out);
    assert!(out.contains("t21\\data\\a_co.paa"), "{}", out);
    assert!(out.contains("t21\\data\\m.rvmat"), "{}", out);
    assert!(out.contains("class = house"), "{}", out);
    assert!(out.contains("autocenter = 0"), "{}", out);
    assert!(out.contains("body"), "{}", out);
    assert!(out.contains("Memory"), "{}", out);
}

/// Names inside a model end up on the terminal; an escape character in them must not reach it.
#[test]
fn inspect_escapes_control_characters_in_names() {
    let mut bytes = std::fs::read(fixture()).unwrap();
    for (from, to) in [
        (&b"body"[..], &b"bo\x1bd"[..]),
        (b"a_co.paa", b"a_c\x1b.paa"),
    ] {
        assert_eq!(from.len(), to.len());
        let at = bytes
            .windows(from.len())
            .position(|w| w == from)
            .expect("name in fixture");
        bytes[at..at + from.len()].copy_from_slice(to);
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("m.p3d"), bytes).unwrap();
    let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("bo\\u{1b}d"), "{out:?}");
    assert!(out.contains("a_c\\u{1b}.paa"), "{out:?}");
    assert!(!out.contains('\x1b'), "{out:?}");
}

/// A LOD with these points. A triangle uses the first three points if `triangle` is true. The
/// tags are written as they are given.
fn mlod_lod(resolution: f32, points: &[(f32, f32, f32)], triangle: bool, tags: Vec<Tagg>) -> LOD {
    let mut lod = LOD::new(resolution);
    for &coords in points {
        let mut point = Point::new();
        point.coords = coords;
        lod.points.push(point);
    }
    if triangle {
        let mut face = Face::new();
        for corner in 0..3 {
            let mut vertex = Vertex::new();
            vertex.point_index = corner;
            face.vertices.push(vertex);
        }
        lod.faces.push(face);
        lod.face_normals.push((0.0, 0.0, -1.0));
    }
    lod.taggs = tags;
    lod
}

fn mass(masses: &[f32]) -> Tagg {
    Tagg::new(
        1,
        "#Mass#",
        masses.iter().flat_map(|m| m.to_le_bytes()).collect(),
    )
}

/// The corners of a proxy at (1, 0, 2): a leg of 1 to +y and a leg of 2 to +z.
const PROXY: [(f32, f32, f32); 3] = [(1.0, 0.0, 2.0), (1.0, 1.0, 2.0), (1.0, 0.0, 4.0)];

/// Takes the last byte from the data of the first tag `name`. [`P3D::write`] refuses a selection of
/// the wrong size, so a test must change the file.
#[expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "test helper")]
fn shorten(bytes: &mut Vec<u8>, name: &str) {
    let marker = format!("\x01{name}\0").into_bytes();
    let at = bytes
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap()
        + marker.len();
    let size = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    bytes[at..at + 4].copy_from_slice(&(size - 1).to_le_bytes());
    bytes.remove(at + 4 + size as usize - 1);
}

/// `inspect` of a model with these LODs, from the line `Selections:` on. The tags in `short` get
/// one byte less.
#[expect(clippy::unwrap_used, reason = "test helper")]
fn inspect_lods(lods: Vec<LOD>, short: &[&str]) -> String {
    let mut p3d = P3D::new(0x101);
    p3d.lods = lods;
    let mut bytes = Vec::new();
    p3d.write(&mut bytes).unwrap();
    for name in short {
        shorten(&mut bytes, name);
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("m.p3d"), bytes).unwrap();
    let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
    assert_eq!(code, 0, "{err}");
    let at = out.find("Selections:").unwrap();
    out[at..].to_string()
}

#[test]
fn inspect_lists_mass_proxies_and_memory_points() {
    let visual = mlod_lod(
        1.0,
        &PROXY,
        true,
        vec![
            Tagg::new(1, "proxy:\\dz\\weapons\\x.001", vec![1, 1, 1, 1]),
            Tagg::new(1, "door", vec![1, 0, 128, 1]),
            Tagg::new(0, "old", Vec::new()),
        ],
    );
    let geometry = mlod_lod(1.0e13, &PROXY[..2], false, vec![mass(&[12.5, 12.5])]);
    let memory = mlod_lod(
        1.0e15,
        &[(0.0, 0.0, 0.0), (0.0, 1.0, 0.0)],
        false,
        vec![
            Tagg::new(1, "start", vec![0, 1]),
            Tagg::new(1, "axis", vec![1, 1]),
            // Neither of these has points to show.
            Tagg::new(1, "empty", vec![0, 0]),
            Tagg::new(0, "off", vec![1, 1]),
        ],
    );
    assert_eq!(
        inspect_lods(vec![visual, geometry, memory], &[]),
        "Selections:
- LOD 0 (Resolution 1): proxy:\\dz\\weapons\\x.001 (3p/1f), door (2p/1f), old (inactive)
- LOD 2 (Memory): start (1p/0f), axis (2p/0f), empty (0p/0f), off (inactive)

Mass:
- LOD 1 (Geometry): 25

Proxies:
- LOD 0: \\dz\\weapons\\x at (1, 0, 2)

Memory points:
- start: (0, 1, 0)
- axis: (0, 0, 0), (0, 1, 0)
"
    );
}

#[test]
fn inspect_shows_a_total_mass_that_is_too_large_for_f32() {
    let geometry = mlod_lod(1.0e13, &PROXY[..2], false, vec![mass(&[3.0e38, 3.0e38])]);
    let out = inspect_lods(vec![geometry], &[]);
    assert!(out.contains("- LOD 0 (Geometry): 6000000"), "{out}");
}

#[test]
fn inspect_survives_a_bad_tag() {
    let visual = mlod_lod(
        1.0,
        &PROXY,
        true,
        vec![
            Tagg::new(1, "short", vec![1, 0, 0, 0]),
            Tagg::new(1, "proxy:a.001", vec![1, 1, 1, 1]),
        ],
    );
    let geometry = mlod_lod(
        1.0e13,
        &PROXY[..1],
        false,
        vec![Tagg::new(1, "#Mass#", vec![0; 3])],
    );
    // 0.1 is not exact: the sum must not show the digits of an `f64`.
    let fire = mlod_lod(7.0e15, &PROXY[..1], false, vec![mass(&[0.1])]);
    let memory = mlod_lod(
        1.0e15,
        &[(f32::NAN, f32::INFINITY, 0.0)],
        false,
        vec![
            Tagg::new(1, "broken", vec![1]),
            Tagg::new(1, "a", vec![1]),
            Tagg::new(1, "a", vec![1]),
        ],
    );
    assert_eq!(
        inspect_lods(vec![visual, geometry, fire, memory], &["short", "broken"]),
        "Selections:
- LOD 0 (Resolution 1): short (unreadable), proxy:a.001 (3p/1f)
- LOD 3 (Memory): broken (unreadable), a (1p/0f), a (1p/0f)

Mass:
- LOD 1 (Geometry): (unreadable)
- LOD 2 (Fire Geometry): 0.1

Proxies:
- LOD 0: a at (1, 0, 2)

Memory points:
- broken: (unreadable)
- a: (NaN, inf, 0)
- a: (NaN, inf, 0)
"
    );
}

#[test]
fn inspect_escapes_names_of_proxies_and_memory_points() {
    let visual = mlod_lod(
        1.0,
        &PROXY,
        true,
        vec![Tagg::new(1, "proxy:a\x1bb.001", vec![1, 1, 1, 1])],
    );
    let memory = mlod_lod(
        1.0e15,
        &PROXY[..1],
        false,
        vec![Tagg::new(1, "c\nd", vec![1])],
    );
    let out = inspect_lods(vec![visual, memory], &[]);
    assert!(
        out.contains("\n- LOD 0: a\\u{1b}b at (1, 0, 2)\n"),
        "{out:?}"
    );
    assert!(out.contains("\n- c\\nd: (1, 0, 2)\n"), "{out:?}");
    assert!(!out.contains('\x1b'), "{out:?}");
}

#[test]
fn inspect_odol_reports_version_for_every_version() {
    let dir = tempfile::tempdir().unwrap();
    for version in [49u32, 52, 57, 58] {
        let mut data = b"ODOL".to_vec();
        data.extend_from_slice(&version.to_le_bytes());
        data.extend_from_slice(b"not a real model");
        std::fs::write(dir.path().join("m.p3d"), &data).unwrap();
        let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
        assert_eq!(code, 0, "{err}");
        assert!(out.contains("ODOL"), "{}", out);
        assert!(out.contains(&format!("Version: {version}")), "{}", out);
    }
}

#[test]
fn inspect_odol_v56_lists_the_contents() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("m.p3d"),
        odol_builder::build(odol_builder::Knobs::default()),
    )
    .unwrap();
    let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
    assert_eq!(code, 0, "{err}");
    insta::assert_snapshot!(out);
}

#[test]
fn inspect_lists_an_old_odol_version() {
    let out = inspect_knobs(odol_builder::Knobs {
        version: 54,
        centre: Some([0.0, 0.18, 0.0]),
        ..Default::default()
    });
    assert!(out.contains("\nVersion: 54\n"), "{out}");
    assert!(out.contains("\nLODs:    2\n"), "{out}");
    assert!(
        out.contains("\nBounding box: (-1, -2, -3) to (1, 2, 3)\nCentre:  (0, 0.18, 0)\n\n"),
        "{out}"
    );
}

#[test]
fn inspect_odol_v56_counts_lods_not_occurrences() {
    let dir = tempfile::tempdir().unwrap();
    let knobs = odol_builder::Knobs {
        repeat_texture: true,
        ..Default::default()
    };
    std::fs::write(dir.path().join("m.p3d"), odol_builder::build(knobs)).unwrap();
    let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("- \\dz\\tex_a_co.paa (1 LODs)"), "{out}");
}

#[test]
fn inspect_odol_v56_names_an_empty_material() {
    let dir = tempfile::tempdir().unwrap();
    let knobs = odol_builder::Knobs {
        empty_material_name: true,
        ..Default::default()
    };
    std::fs::write(dir.path().join("m.p3d"), odol_builder::build(knobs)).unwrap();
    let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Materials:\n- (none) (1 LODs)\n"), "{out}");
}

#[expect(clippy::unwrap_used, reason = "test helper")]
fn inspect_knobs(knobs: odol_builder::Knobs) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("m.p3d"), odol_builder::build(knobs)).unwrap();
    let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
    assert_eq!(code, 0, "{err}");
    out
}

#[test]
fn inspect_odol_v56_without_skeleton() {
    let out = inspect_knobs(odol_builder::Knobs {
        no_skeleton: true,
        ..Default::default()
    });
    assert!(out.contains("\nSkeleton: none\n"), "{out}");
}

#[test]
fn inspect_odol_v56_lists_a_repeated_material_once_per_lod() {
    let out = inspect_knobs(odol_builder::Knobs {
        repeat_material: true,
        ..Default::default()
    });
    assert!(
        out.contains("Materials:\n- \\dz\\mat.rvmat (1 LODs)\n\n"),
        "{out}"
    );
}

#[test]
fn inspect_odol_v56_leaves_out_empty_class_and_damage() {
    let out = inspect_knobs(odol_builder::Knobs {
        empty_class_damage: true,
        ..Default::default()
    });
    assert!(!out.contains("Class:"), "{out}");
    assert!(!out.contains("Damage:"), "{out}");
    assert!(out.contains("\nMass:    12.5\n"), "{out}");
}

#[test]
fn inspect_odol_v56_leaves_out_empty_sections() {
    let out = inspect_knobs(odol_builder::Knobs {
        bare: true,
        ..Default::default()
    });
    for section in [
        "Textures:",
        "Materials:",
        "Proxies:",
        "Properties:",
        "Selections:",
        "Animations:",
    ] {
        assert!(!out.contains(section), "{section} in {out}");
    }
    assert!(out.contains("Faces"), "{out}");
    assert!(!out.ends_with("\n\n"), "{out:?}");
}

#[test]
fn inspect_odol_v56_escapes_control_characters() {
    let dir = tempfile::tempdir().unwrap();
    let knobs = odol_builder::Knobs {
        control_char_name: true,
        ..Default::default()
    };
    std::fs::write(dir.path().join("m.p3d"), odol_builder::build(knobs)).unwrap();
    let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(
        out.contains("\n- LOD 0 (Resolution 1): bo\\u{1b}dy\n"),
        "{out:?}"
    );
    assert!(!out.contains('\x1b'), "{out:?}");
}

#[test]
fn inspect_odol_broken_is_an_error_for_every_decoded_version() {
    let dir = tempfile::tempdir().unwrap();
    for version in 53..=56 {
        let knobs = odol_builder::Knobs {
            version,
            lod_count: Some(u32::MAX),
            ..Default::default()
        };
        std::fs::write(dir.path().join("m.p3d"), odol_builder::build(knobs)).unwrap();
        let (code, _, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
        assert_eq!(code, 1, "version {version}: {err}");
        assert!(err.contains("Failed to read model:"), "{version}: {err}");
    }
}

#[test]
fn inspect_odol_v58_notes_which_versions_are_decoded() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = b"ODOL".to_vec();
    data.extend_from_slice(&58u32.to_le_bytes());
    data.extend_from_slice(b"not a real model");
    std::fs::write(dir.path().join("m.p3d"), &data).unwrap();
    let (code, out, err) = dayzmake(&["inspect", "m.p3d"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Version: 58"), "{out}");
    assert!(out.contains("only versions 53 to 56 are decoded"), "{out}");
}

#[cfg(unix)]
#[test]
fn build_warns_about_missing_textures_without_proton() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(src.join("data")).unwrap();
    std::fs::write(src.join("$PBOPREFIX$"), "t21\n").unwrap();
    std::fs::write(src.join("data/a_co.paa"), b"x").unwrap();
    std::fs::write(src.join("data/m.rvmat"), "class StageTI {};\n").unwrap();
    std::fs::copy(fixture(), src.join("model.p3d")).unwrap();

    let (code, _, err) = dayzmake(&["build", "src", "out.pbo"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("missing-texture"), "{}", err);
    assert!(err.contains("gone_co.paa"), "{}", err);
    assert!(
        !err.contains("a_co.paa"),
        "an existing texture was reported: {err}"
    );
    assert!(
        !err.contains("argb"),
        "a procedural texture was reported: {err}"
    );
    assert!(!err.contains("missing-material"), "{}", err);

    // the case of the file name doesn't matter, and the warning can be muted
    std::fs::rename(src.join("data/m.rvmat"), src.join("data/M.RVMAT")).unwrap();
    std::fs::remove_file(src.join("data/a_co.paa")).unwrap();
    let (code, _, err) = dayzmake(
        &["build", "-f", "-w", "missing-texture", "src", "out.pbo"],
        dir.path(),
    );
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("missing-texture"), "{}", err);
    assert!(!err.contains("missing-material"), "{}", err);
}

/// A model that `model check` gives one error (`model-no-component`), one warning
/// (`model-absolute-path`) and one note (`model-no-autocenter`). It names no file of the addon.
#[expect(clippy::unwrap_used, reason = "test helper")]
fn faulty_model() -> Vec<u8> {
    let mut lod = LOD::new(1.0e13);
    lod.points = (0..3).map(|_| Point::new()).collect();
    lod.face_normals.push((0.0, 0.0, 0.0));
    let mut face = Face::new();
    face.texture = "P:\\x_co.paa".into();
    face.vertices = (0..3)
        .map(|index| {
            let mut vertex = Vertex::new();
            vertex.point_index = index;
            vertex
        })
        .collect();
    lod.faces.push(face);
    let mut p3d = P3D::new(0x101);
    p3d.lods = vec![lod];
    let mut data = Vec::new();
    p3d.write(&mut data).unwrap();
    data
}

/// A folder with the addon `src`, which holds the faulty model.
#[expect(clippy::unwrap_used, reason = "test helper")]
fn faulty_addon() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("$PBOPREFIX$"), "t21\n").unwrap();
    std::fs::write(src.join("model.p3d"), faulty_model()).unwrap();
    dir
}

#[cfg(unix)]
const NO_COMPONENT: &str = "In file model.p3d: warning: LOD 0 (Geometry): ";

// on Windows the build of a model needs the real binarize.exe
#[cfg(unix)]
#[test]
fn build_check_models_warns_and_still_builds() {
    let dir = faulty_addon();
    let (code, _, err) = dayzmake(&["build", "--check-models", "src", "out.pbo"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(dir.path().join("out.pbo").is_file());
    // The error and the warning of the check are warnings of the build, the note is not there.
    for code in ["[model-no-component]", "[model-absolute-path]"] {
        let line = err.lines().find(|line| line.ends_with(code));
        assert!(line.is_some_and(|l| l.starts_with(NO_COMPONENT)), "{err}");
    }
    assert!(!err.contains("model-no-autocenter"), "{err}");
}

// on Windows the build of a model needs the real binarize.exe
#[cfg(unix)]
#[test]
fn build_without_the_option_does_not_check() {
    let dir = faulty_addon();
    let (code, _, err) = dayzmake(&["build", "src", "out.pbo"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("model-no-component"), "{err}");
    assert!(!err.contains("model-absolute-path"), "{err}");
}

// on Windows the build of a model needs the real binarize.exe
#[cfg(unix)]
#[test]
fn the_code_mutes_the_warning() {
    let dir = faulty_addon();
    let (code, _, err) = dayzmake(
        &[
            "build",
            "--check-models",
            "-w",
            "model-no-component",
            "src",
            "out.pbo",
        ],
        dir.path(),
    );
    assert_eq!(code, 0, "{err}");
    assert!(!err.contains("model-no-component"), "{err}");
    assert!(err.contains("model-absolute-path"), "{err}");
}

// on Windows the build of a model needs the real binarize.exe
#[cfg(unix)]
#[test]
fn the_option_does_not_change_the_pbo() {
    let dir = faulty_addon();
    for args in [
        &["build", "src", "a.pbo"][..],
        &["build", "--check-models", "src", "b.pbo"],
    ] {
        let (code, _, err) = dayzmake(args, dir.path());
        assert_eq!(code, 0, "{err}");
    }
    assert_eq!(
        std::fs::read(dir.path().join("a.pbo")).unwrap(),
        std::fs::read(dir.path().join("b.pbo")).unwrap()
    );
}

#[test]
fn check_models_works_with_nobin() {
    let dir = faulty_addon();
    let src = dir.path().join("src");
    std::fs::write(src.join("$NOBIN$"), "").unwrap();
    // A binarized model cannot be checked and is left out; a file that is no model is named.
    std::fs::write(src.join("done.p3d"), b"ODOL\x38\0\0\0").unwrap();
    std::fs::write(src.join("junk.p3d"), b"junk").unwrap();
    let (code, _, err) = dayzmake(&["build", "--check-models", "src", "out.pbo"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("[model-no-component]"), "{err}");
    assert!(!err.contains("done.p3d"), "{err}");
    assert!(
        err.contains("In file junk.p3d: warning: Cannot check the model: "),
        "{err}"
    );
    // without a binarization there is no check of the textures
    assert!(!err.contains("missing-texture"), "{err}");
    assert!(!err.contains("textures and materials"), "{err}");
}

// on Windows the build of a model needs the real binarize.exe
#[cfg(unix)]
#[test]
fn check_models_keeps_the_check_of_the_textures() {
    let dir = faulty_addon();
    let src = dir.path().join("src");
    std::fs::copy(fixture(), src.join("small.p3d")).unwrap();
    std::fs::write(src.join("junk.p3d"), b"junk").unwrap();
    let (code, _, err) = dayzmake(&["build", "--check-models", "src", "out.pbo"], dir.path());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("[missing-texture]"), "{err}");
    assert!(err.contains("[model-no-component]"), "{err}");
    // one warning for a file that is not a model, not one for each check
    assert_eq!(err.matches("[model-unreadable]").count(), 1, "{err}");
}
