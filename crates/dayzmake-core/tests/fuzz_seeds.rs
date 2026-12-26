//! Runs every fuzz corpus seed (and every committed crash regression input) through the
//! same readers the fuzz targets call, so that `cargo test` catches panics without nightly.

use std::fs;
use std::io::{self, Cursor};
use std::path::Path;

use dayzmake_core::building::{Meshes, building_shape};
use dayzmake_core::config::Config;
use dayzmake_core::measure::{ModelShape, measure};
#[cfg(feature = "navmesh")]
use dayzmake_core::navmesh::capture::{Capture, CaptureWriter};
#[cfg(feature = "navmesh")]
use dayzmake_core::navmesh::detour::{NavMesh, NavMeshSet, TileData};
#[cfg(feature = "navmesh")]
use dayzmake_core::navmesh::islands::filter_islands;
#[cfg(feature = "navmesh")]
use dayzmake_core::navmesh::wire::{TileInput, WorldParams};
use dayzmake_core::odol::{MeshLods, Odol, ReadOptions};
use dayzmake_core::p3d::check::CheckOptions;
#[cfg(feature = "p3d-json")]
use dayzmake_core::p3d::json::{from_json, to_json};
use dayzmake_core::p3d::{P3D, TagData};
use dayzmake_core::paa::Paa;
use dayzmake_core::pbo::PBO;
use dayzmake_core::rvmat::{Rvmat, procedural_colour};
#[cfg(feature = "sign")]
use dayzmake_core::sign::{BIPrivateKey, BIPublicKey, BISign};
use dayzmake_core::warning::Warnings;

fn seeds(target: &str) -> io::Result<Vec<Vec<u8>>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/corpus")
        .join(target);
    let mut paths = Vec::new();
    for entry in fs::read_dir(&dir)? {
        paths.push(entry?.path());
    }
    paths.sort();
    assert!(!paths.is_empty(), "no seeds in {}", dir.display());
    paths.iter().map(fs::read).collect()
}

#[test]
fn pbo_read_seeds() -> io::Result<()> {
    for data in seeds("pbo_read")? {
        let mut headers = &data[..];
        let _ = PBO::read_headers(&mut headers);
        let mut input = &data[..];
        if let Ok(pbo) = PBO::read(&mut input) {
            for name in pbo.entry_names() {
                let _ = pbo.file_data(name);
            }
        }
    }
    Ok(())
}

#[test]
fn config_rapified_seeds() -> io::Result<()> {
    for data in seeds("config_rapified")? {
        let _ = Config::read_rapified(&mut Cursor::new(&data));
    }
    Ok(())
}

#[test]
fn config_parse_seeds() -> io::Result<()> {
    for data in seeds("config_parse")? {
        let input = String::from_utf8_lossy(&data).into_owned();
        // Same as the fuzz target: includes (also `# include`, `#\tinclude`) read host files, so any
        // seed containing "include" is skipped.
        if input.contains("include") {
            continue;
        }
        let mut warnings = Warnings::default();
        let _ = Config::from_string(input, None, &[], &mut warnings);
    }
    Ok(())
}

#[test]
fn paa_read_seeds() -> io::Result<()> {
    for data in seeds("paa_read")? {
        if let Ok(paa) = Paa::read(&mut Cursor::new(&data)) {
            #[cfg(feature = "image")]
            let _ = paa.to_dynamic_image();
            // one index past the last one covers the error of an index that is not there
            for index in 0..=paa.mipmap_count() {
                let _ = paa.mipmap(index);
            }
        }
    }
    Ok(())
}

#[cfg(feature = "p3d-json")]
#[test]
fn p3d_json_seeds() -> io::Result<()> {
    for data in seeds("p3d_json")? {
        // the same calls as the fuzz target `p3d_json`
        let text = std::str::from_utf8(&data);
        let from_text = text.ok().and_then(|text| from_json(text).ok());
        for model in [from_text, P3D::read(&mut &data[..]).ok()]
            .into_iter()
            .flatten()
        {
            let mut bytes = Vec::new();
            if model.write(&mut bytes).is_ok() {
                let mut again = Vec::new();
                from_json(&to_json(&model)?)?.write(&mut again)?;
                assert_eq!(again, bytes);
            }
        }
    }
    Ok(())
}

#[test]
fn p3d_read_seeds() -> io::Result<()> {
    for data in seeds("p3d_read")? {
        let mut input = &data[..];
        // the same calls as the fuzz target `p3d_read`
        if let Ok(model) = P3D::read(&mut input) {
            let _ = model.check(&CheckOptions::new());
            for lod in &model.lods {
                let counts = lod.counts();
                for tagg in &lod.taggs {
                    let _ = TagData::decode(tagg, counts);
                }
            }
        }
        if let Ok(shape) = ModelShape::read(&data) {
            let _ = measure(&shape, &|_| 0.0);
        }
    }
    Ok(())
}

#[cfg(feature = "sign")]
#[test]
fn sign_read_seeds() -> io::Result<()> {
    for data in seeds("sign_read")? {
        let _ = BIPrivateKey::read(&mut &data[..]);
        let _ = BIPublicKey::read(&mut &data[..]);
        let _ = BISign::read(&mut &data[..]);
    }
    Ok(())
}

#[cfg(feature = "sign")]
#[test]
fn sign_verify_seeds() -> io::Result<()> {
    use dayzmake_core::sign::BISignVersion;

    // the same layout and calls as the fuzz target `sign_verify`
    let template = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/bi/sign/testsig.pbo"),
    )?;
    for data in seeds("sign_verify")? {
        let [a, b, c, d, rest @ ..] = &data[..] else {
            continue;
        };
        let key_len = usize::from(u16::from_be_bytes([*a, *b])).min(rest.len());
        let (key, rest) = rest.split_at(key_len);
        let sig_len = usize::from(u16::from_be_bytes([*c, *d])).min(rest.len());
        let (sig, private) = rest.split_at(sig_len);
        let pbo = PBO::read(&mut Cursor::new(&template))?;
        if let (Ok(key), Ok(sig)) = (
            BIPublicKey::read(&mut &key[..]),
            BISign::read(&mut &sig[..]),
        ) {
            let _ = key.verify(&pbo, &sig);
        }
        if let Ok(private) = BIPrivateKey::read(&mut &private[..]) {
            let _ = private.sign(&pbo, BISignVersion::V3);
        }
    }
    Ok(())
}

#[cfg(feature = "index")]
#[test]
fn stringtable_read_seeds() -> io::Result<()> {
    use dayzmake_core::index::stringtable::{Stringtable, resolve};
    for data in seeds("stringtable_read")? {
        let mut warnings = Warnings::new();
        // the same calls as the fuzz target `stringtable_read`
        let Ok(table) = Stringtable::read_csv(&data[..], &mut warnings) else {
            continue;
        };
        for language in table.languages() {
            let _ = table.lookup("$STR_a", language);
            let _ = resolve(&table, "$STR_a", language);
        }
        let mut merged = table.clone();
        merged.merge(table);
    }
    Ok(())
}

#[test]
fn odol_read_seeds() -> io::Result<()> {
    let meshes = ReadOptions::new().meshes(MeshLods::All);
    for data in seeds("odol_read")? {
        let _ = Odol::read(&mut Cursor::new(&data));
        let _ = Odol::read_with(&mut Cursor::new(&data), &meshes);
    }
    Ok(())
}

#[test]
fn building_shape_seeds() -> io::Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/building_shape");
    // these seeds have a known outcome: whether they read, and then give a shape
    let named = [
        ("cut_short", false),
        ("door_valid", true),
        ("far_out", false),
        ("mlod_valid", true),
        ("shed_valid", true),
    ];
    for (name, good) in named {
        let result = Meshes::read(&fs::read(dir.join(name))?);
        assert_eq!(result.is_ok(), good, "seed {name}");
        if let Ok(meshes) = result {
            let meshes = meshes.ok_or_else(|| io::Error::other(format!("{name}: no meshes")))?;
            assert!(building_shape(&meshes)?.is_some(), "seed {name}");
        }
    }
    // all others: an error or a shape, never a panic
    for data in seeds("building_shape")? {
        if let Ok(Some(meshes)) = Meshes::read(&data) {
            let _ = building_shape(&meshes);
        }
    }
    Ok(())
}

#[cfg(feature = "index")]
#[test]
fn corrections_parse_seeds() -> io::Result<()> {
    use dayzmake_core::building::Corrections;

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/corrections_parse");
    let read = |name: &str| fs::read_to_string(dir.join(name));
    assert_eq!(Corrections::parse(&read("all_keys")?)?.iter().count(), 1);
    for name in ["no_made_for", "cut_short", "deep"] {
        assert!(Corrections::parse(&read(name)?).is_err(), "seed {name}");
    }
    for data in seeds("corrections_parse")? {
        if let Ok(text) = String::from_utf8(data) {
            let _ = Corrections::parse(&text);
        }
    }
    Ok(())
}

#[cfg(feature = "render")]
#[test]
fn render_model_seeds() -> io::Result<()> {
    use std::collections::BTreeMap;

    use dayzmake_core::render::{Assets, RenderOptions, SceneOptions, model_scene, render};

    struct Same(Vec<u8>);
    impl Assets for Same {
        fn read(&mut self, _: &str) -> Option<io::Result<Vec<u8>>> {
            Some(Ok(self.0.clone()))
        }
    }

    let mut drawn = 0_u32;
    for data in seeds("render_model")? {
        // the same options and calls as the fuzz target `render_model`
        let mut options = SceneOptions::default();
        options.start_values = Some(BTreeMap::new());
        options.textures = BTreeMap::from([("camo".to_owned(), "camo_co.paa".to_owned())]);
        options.materials = BTreeMap::from([("body".to_owned(), "body.rvmat".to_owned())]);
        options.max_triangles = 2000;
        options.max_texture_bytes = 1 << 20;
        let mut assets = Same(data.clone());
        let mut warnings = Warnings::new();
        if let Ok(scene) = model_scene(&data, &mut assets, &options, &mut warnings) {
            drawn += u32::from(!scene.triangles.is_empty());
            let _ = render(&scene, &RenderOptions::new(64, 64, None));
        }
    }
    // a seed that never gives triangles would test nothing
    assert!(drawn >= 3, "only {drawn} seeds gave triangles");
    Ok(())
}

#[test]
fn rvmat_read_seeds() -> io::Result<()> {
    for data in seeds("rvmat_read")? {
        // the same calls as the fuzz target `rvmat_read`
        let Ok(rvmat) = Rvmat::read(&mut Cursor::new(&data)) else {
            continue;
        };
        for stage in &rvmat.stages {
            let _ = procedural_colour(&stage.texture);
            let _ = procedural_colour(&stage.uv_source);
        }
    }
    Ok(())
}

#[cfg(feature = "navmesh")]
#[test]
fn navmesh_wire_seeds() -> io::Result<()> {
    for seed in seeds("navmesh_wire")? {
        // Same as the fuzz target: the first byte selects the reader.
        let Some((&selector, data)) = seed.split_first() else {
            continue;
        };
        if selector & 1 == 1 {
            if let Ok(capture) = Capture::read(&mut &data[..]) {
                let mut out = Vec::new();
                let mut w = CaptureWriter::new(&mut out, capture.params())?;
                for t in capture.tiles() {
                    w.add(t)?;
                }
                let again = Capture::read(&mut &out[..])?;
                assert_eq!(again.params().encode(), capture.params().encode());
                assert_eq!(again.tiles().len(), capture.tiles().len());
                for (a, b) in again.tiles().iter().zip(capture.tiles()) {
                    assert_eq!(a.encode(), b.encode());
                }
            }
            continue;
        }
        // What parses must encode and parse again to the same bytes.
        if let Ok(world) = WorldParams::parse(data) {
            let bytes = world.encode();
            assert_eq!(WorldParams::parse(&bytes)?.encode(), bytes);
        }
        let _ = WorldParams::parse_message(data);
        if let Ok(tile) = TileInput::parse(data) {
            let bytes = tile.encode();
            let again = TileInput::parse(&bytes)?;
            assert_eq!(again.encode(), bytes);
        }
    }
    Ok(())
}

#[cfg(feature = "navmesh")]
#[test]
fn navmesh_nm_seeds() -> io::Result<()> {
    let mut flooded = 0_u32;
    for seed in seeds("navmesh_nm")? {
        // Same as the fuzz target: the first byte selects the reader.
        let Some((&selector, data)) = seed.split_first() else {
            continue;
        };
        if selector & 1 == 1 {
            if let Ok(tile) = TileData::parse(data) {
                let bytes = tile.to_bytes();
                assert_eq!(bytes, data, "write(parse(d)) != d");
                assert_eq!(TileData::parse(&bytes)?.to_bytes(), bytes);
            }
            continue;
        }
        if let Ok(set) = NavMeshSet::read(&mut &data[..]) {
            // Linking and the island flood, as in the fuzz target.
            if let Ok(mut mesh) = NavMesh::from_set(&set) {
                let centre = set.tiles.first().map_or([0.0; 3], |t| {
                    let (lo, hi) = (t.data.header.bmin, t.data.header.bmax);
                    [0, 1, 2].map(|i| lo[i] * 0.5 + hi[i] * 0.5)
                });
                for seed in [centre, [f32::NAN; 3], [0.0; 3]] {
                    let first = filter_islands(&mut mesh, seed);
                    assert_eq!(filter_islands(&mut mesh, seed), first);
                    flooded += u32::from(first.is_some());
                }
            }
            let mut bytes = Vec::new();
            if set.write(&mut bytes).is_ok() {
                let again = NavMeshSet::read(&mut &bytes[..])?;
                let mut second = Vec::new();
                again.write(&mut second)?;
                assert_eq!(second, bytes);
            }
        }
    }
    // The islands_* seeds reach the flood (a seed that never links would test nothing).
    assert!(flooded >= 3, "only {flooded} floods ran");
    Ok(())
}

#[cfg(feature = "navmesh")]
#[test]
fn navmesh_capture_index_seeds() -> io::Result<()> {
    use dayzmake_core::navmesh::capture::{CaptureFile, CaptureFileOptions};
    use dayzmake_core::warning::Warnings;
    for data in seeds("navmesh_capture_index")? {
        // Same as the fuzz target: the index agrees with reading the whole capture.
        let indexed = CaptureFile::from_reader(
            Cursor::new(data.clone()),
            &CaptureFileOptions::new(),
            &mut Warnings::new(),
        );
        let Ok(indexed) = indexed else {
            continue;
        };
        let _ = indexed.bounds();
        if let Ok(whole) = Capture::read(&mut &data[..]) {
            for t in whole.tiles() {
                if let Ok(Some(found)) = indexed.tile(t.x, t.z) {
                    assert_eq!(found.encode(), t.encode());
                }
            }
        } else {
            for z in 0..4 {
                for x in 0..4 {
                    let _ = indexed.tile(x, z);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn paa_lzo_roundtrip_seeds() -> io::Result<()> {
    for data in seeds("paa_lzo_roundtrip")? {
        let compressed = rust_lzo1x::compress(&data);
        let back = rust_lzo1x::decompress(&compressed, data.len());
        assert_eq!(back.as_deref().ok(), Some(&data[..]));
        // the result does not matter: arbitrary bytes are rarely a stream; only a panic is a failure
        let _ = rust_lzo1x::decompress(&data, data.len());
        if !data.is_empty() && data.len() % 8 == 0 && data.len() <= 0x7fff {
            let width = u16::try_from(data.len() / 2).expect("at most 0x7fff");
            let mut file = Vec::new();
            file.extend(0xff01_u16.to_le_bytes());
            file.extend(0_u16.to_le_bytes());
            file.extend((width | 0x8000).to_le_bytes());
            file.extend(4_u16.to_le_bytes());
            let size = u32::try_from(compressed.len()).expect("small");
            file.extend(&size.to_le_bytes()[..3]);
            file.extend(&compressed);
            file.extend([0_u8; 6]);
            let paa = Paa::read(&mut Cursor::new(&file)).expect("the wrapped mipmap reads");
            assert_eq!(paa.mipmap(0).expect("mipmap 0").bytes, data);
        }
    }
    Ok(())
}
