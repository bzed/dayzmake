//! Reading `.rvmat` materials: the stages of a material and the colour of a procedural texture.

#![expect(
    clippy::expect_used,
    reason = "tests of the reader; a failing expect is a failing test"
)]

use std::io::Cursor;

use dayzmake_core::config::Config;
use dayzmake_core::rvmat::{Rvmat, RvmatStage, UvTransform, procedural_colour};
use dayzmake_core::warning::Warnings;

/// A synthetic material: two ambient terms, then two stages.
const TEXT: &str = r##"ambient[] = {1, 1, 1, 1};
diffuse[] = {1, 1, 1, 1};
class Stage1
{
    texture = "dz\data\data\wood_co.paa";
    uvSource = "tex";
};
class Stage2
{
    texture = "#(argb,8,8,3)color(0.5,0.5,0.5,1,CO)";
    uvSource = "uvSet1";
};
"##;

/// The same text as a rapified config, written by the core's own rapifier.
fn rapified(text: &str) -> Vec<u8> {
    let config = Config::from_string(text.to_string(), None, &[], &mut Warnings::new())
        .expect("the text parses as a config");
    config
        .to_cursor()
        .expect("the config rapifies")
        .into_inner()
        .into_vec()
}

/// The stages come back in file order with their `texture` and `uvSource`, from the text form and from the
/// rapified form of the same material.
#[test]
fn stages_read_from_text_and_rapified() {
    let expected = [
        RvmatStage::new("Stage1", r"dz\data\data\wood_co.paa", "tex"),
        RvmatStage::new("Stage2", "#(argb,8,8,3)color(0.5,0.5,0.5,1,CO)", "uvSet1"),
    ];

    let text = Rvmat::read(&mut Cursor::new(TEXT.as_bytes())).expect("the text material reads");
    assert_eq!(text.stages, expected);

    let bytes = rapified(TEXT);
    let binary = Rvmat::read(&mut Cursor::new(&bytes)).expect("the rapified material reads");
    assert_eq!(binary.stages, expected);
}

/// A material without stages reads with none, and the empty material equals the default one.
#[test]
fn a_material_without_stages_has_none() {
    let text = "ambient[] = {1, 1, 1, 1};\n";
    let rvmat = Rvmat::read(&mut Cursor::new(text.as_bytes())).expect("the material reads");
    assert_eq!(rvmat, Rvmat::new());
    assert_eq!(rvmat, Rvmat::default());
}

/// A stage that has no `texture` or no `uvSource` gets an empty string for it.
#[test]
fn a_missing_field_is_an_empty_string() {
    let text = r#"class Stage1 { texture = "a.paa"; };
class Stage2 { uvSource = "uvSet1"; };
class Stage3 { };
"#;
    let rvmat = Rvmat::read(&mut Cursor::new(text.as_bytes())).expect("the material reads");
    assert_eq!(
        rvmat.stages,
        [
            RvmatStage::new("Stage1", "a.paa", ""),
            RvmatStage::new("Stage2", "", "uvSet1"),
            RvmatStage::new("Stage3", "", ""),
        ]
    );
}

/// Only class entries whose name starts with `Stage`, in any case, are stages; other entries are not.
#[test]
fn only_stage_classes_are_stages() {
    let text = r#"ambient[] = {1, 1, 1, 1};
class stageA { texture = "a.paa"; };
class STAGEB { texture = "b.paa"; };
class Stages { texture = "c.paa"; };
class Stage { texture = "d.paa"; };
class Other { texture = "e.paa"; };
texture = "not-a-class.paa";
"#;
    let rvmat = Rvmat::read(&mut Cursor::new(text.as_bytes())).expect("the material reads");
    let names: Vec<&str> = rvmat.stages.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["stageA", "STAGEB", "Stages", "Stage"]);
    assert_eq!(rvmat.stages[3].texture, "d.paa");
}

/// A text material that includes a file is an error: the reader never looks at the file system for it.
#[test]
fn an_include_is_an_error() {
    let text = "#include \"does_not_exist.hpp\"\nclass Stage1 { texture = \"a.paa\"; };\n";
    let error = Rvmat::read(&mut Cursor::new(text.as_bytes())).expect_err("the include fails");
    assert!(error.to_string().contains("does_not_exist.hpp"), "{error}");
    // also in the absolute form, which the preprocessor searches for in its folders
    let text = "#include \"\\dz\\data\\x.hpp\"\nclass Stage1 { };\n";
    let error = Rvmat::read(&mut Cursor::new(text.as_bytes())).expect_err("the include fails");
    assert!(error.to_string().contains("x.hpp"), "{error}");
}

/// A file that is neither a text nor a rapified config is an error, and a very large file is refused before
/// it is read.
#[test]
fn broken_input_is_an_error() {
    // not UTF-8, so not a text config and not a rapified one
    let mut bytes = vec![0xff_u8; 32];
    bytes[0] = 0;
    let error = Rvmat::read(&mut Cursor::new(&bytes)).expect_err("garbage fails");
    assert!(
        error.to_string().contains("Failed to read the material"),
        "{error}"
    );

    // a megabyte of text is above the size limit
    let huge = "#".repeat(2 * 1024 * 1024);
    let error = Rvmat::read(&mut Cursor::new(huge.as_bytes())).expect_err("the size fails");
    assert!(error.to_string().contains("limit"), "{error}");
}

/// `#(argb,W,H,M)color(r,g,b,a[,tag])` gives the colour; the values are the four components, and the tag is
/// ignored.
#[test]
fn procedural_colour_parses_rgba() {
    assert_eq!(
        procedural_colour("#(argb,8,8,3)color(0.5,0.5,0.5,1,CO)"),
        Some([0.5, 0.5, 0.5, 1.0])
    );
    assert_eq!(
        procedural_colour("#(argb,8,8,3)color(1,0,0,1)"),
        Some([1.0, 0.0, 0.0, 1.0])
    );
    assert_eq!(
        procedural_colour("#(argb,8,8,3)color(0.25,0.5,0.75,0.125,DXTA)"),
        Some([0.25, 0.5, 0.75, 0.125])
    );
}

/// Spaces between the parts and upper case letters do not change the colour.
#[test]
fn procedural_colour_allows_spaces_and_upper_case() {
    assert_eq!(
        procedural_colour(" #( ARGB , 8 , 8 , 3 ) COLOR ( 0.25 , 0.5 , 0.75 , 1.0 , co ) "),
        Some([0.25, 0.5, 0.75, 1.0])
    );
    assert_eq!(
        procedural_colour("#(Argb,8,8,3)Color(1,1,1,0)"),
        Some([1.0, 1.0, 1.0, 0.0])
    );
}

/// A colour with a value that is missing, is not a number or is not finite gives none.
#[test]
fn a_broken_procedural_colour_is_none() {
    for texture in [
        "#(argb,8,8,3)color(0.5,0.5,0.5)",
        "#(argb,8,8,3)color(0.5,0.5,0.5,)",
        "#(argb,8,8,3)color(0.5,0.5,,1)",
        "#(argb,8,8,3)color(,0.5,0.5,1)",
        "#(argb,8,8,3)color(0.5,0.5,0.5,two)",
        "#(argb,8,8,3)color(0.5,0.5,0.5,nan)",
        "#(argb,8,8,3)color(0.5,0.5,0.5,inf)",
        "#(argb,8,8,3)color(0.5,0.5,0.5,-inf)",
        "#(argb,8,8,3)color(0.5,0.5,0.5,1e999)",
        "#(argb,8,8,3)color(0.5,0.5,0.5,1,CO,2)",
        "#(argb,8,8,3)color(0.5,0.5,0.5,1,CO) extra",
        "#(argb,8,8,3)color",
        "#(argb,8,8,3)",
        "#(argb,8,8)color(0.5,0.5,0.5,1)",
        "#(argb,8,8,3,4)color(0.5,0.5,0.5,1)",
        "",
    ] {
        assert_eq!(procedural_colour(texture), None, "{texture}");
    }
}

/// Procedural textures other than a colour, and plain file names, give none.
#[test]
fn other_procedurals_are_none() {
    assert_eq!(procedural_colour("#(ai,64,64,1)fresnel(1.3,7)"), None);
    assert_eq!(procedural_colour("#(ai,64,64,1)fresnel(1.3,7,0.5)"), None);
    // a colour under another format tag is not the format this function reads
    assert_eq!(procedural_colour("#(rgb,8,8,3)color(0.5,0.5,0.5,1)"), None);
    assert_eq!(procedural_colour(r"dz\data\data\wood_co.paa"), None);
    assert_eq!(
        procedural_colour("#(argb,8,8,3)colour(0.5,0.5,0.5,1)"),
        None
    );
}

/// A multi material in the form of the game files: the stages name a `TexGen`, and one inherits another.
const MULTI: &str = r#"PixelShaderID = "Multi";
class TexGen0
{
    uvSource = "tex";
    class uvTransform
    {
        aside[] = {1.75, 0, 0};
        up[] = {0, 1.75, 0};
        dir[] = {0, -1, 0};
        pos[] = {0, 0.15, 0};
    };
};
class TexGen4 : TexGen0
{
    uvSource = "tex1";
};
class TexGen5 : TexGen4 {};
class Stage0 { texture = "a_co.paa"; texGen = "0"; };
class Stage1 { texture = "b_co.paa"; texGen = 5; };
class Stage2
{
    texture = "c_co.paa";
    uvSource = "tex";
    class uvTransform { aside[] = {2, 0, 0}; pos[] = {"0.5", 0, 0}; };
};
class Stage3 { texture = "d_co.paa"; texGen = "9"; };
"#;

#[test]
fn the_shader_and_the_uv_of_each_stage_are_read() {
    let identity = UvTransform::IDENTITY;
    let scaled = UvTransform::new(
        [1.75, 0.0, 0.0],
        [0.0, 1.75, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.15, 0.0],
    );
    let inline = UvTransform::new([2.0, 0.0, 0.0], identity.up, identity.dir, [0.5, 0.0, 0.0]);
    for bytes in [MULTI.as_bytes().to_vec(), rapified(MULTI)] {
        let rvmat = Rvmat::read(&mut Cursor::new(&bytes)).expect("reads");
        assert_eq!(rvmat.pixel_shader, "Multi");
        let uv: Vec<_> = rvmat
            .stages
            .iter()
            .map(|stage| (stage.uv_source.as_str(), stage.transform))
            .collect();
        // Stage1 takes its source from TexGen4 and its transform from TexGen0, over two parents
        assert_eq!(
            uv,
            [
                ("tex", scaled),
                ("tex1", scaled),
                ("tex", inline),
                ("", identity)
            ]
        );
    }
}

#[test]
fn tex_gens_that_inherit_each_other_end() {
    let text = r#"class TexGen0;
class TexGen1 : TexGen1 {};
class Stage0 { texGen = 1; };
class Stage1 { texGen = -5; };
class Stage2 { texGen = "x"; };
"#;
    let rvmat = Rvmat::read(&mut Cursor::new(text.as_bytes()));
    if let Ok(rvmat) = rvmat {
        assert!(rvmat.stages.iter().all(|stage| stage.uv_source.is_empty()));
    }
}
