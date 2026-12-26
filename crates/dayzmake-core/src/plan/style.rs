//! The colours, widths and dashes of a plan: the one table from which the SVG and the pixels are made.

/// A colour as 0xRRGGBB.
pub(crate) type Rgb = u32;

/// The colours of one theme.
pub(crate) struct Colours {
    pub(crate) ground: Rgb,
    /// The floors, the lowest first.
    pub(crate) floors: [Rgb; 5],
    pub(crate) edges: Rgb,
    /// The walls, the zero and the inner doors.
    pub(crate) ink: Rgb,
    pub(crate) rect: Rgb,
    pub(crate) door: Rgb,
    pub(crate) opening: Rgb,
}

pub(crate) const LIGHT: Colours = Colours {
    ground: 0x00fb_fdfd,
    floors: [
        0x00ef_f3f4,
        0x00e5_ecee,
        0x00db_e4e7,
        0x00d1_dce0,
        0x00c7_d4d9,
    ],
    edges: 0x00c3_ced3,
    ink: 0x0014_232b,
    rect: 0x0052_656f,
    door: 0x0000_5fb8,
    opening: 0x00b8_4a00,
};

pub(crate) const DARK: Colours = Colours {
    ground: 0x0026_3237,
    floors: [
        0x0021_2b30,
        0x001c_2529,
        0x0017_1f23,
        0x0012_191c,
        0x000d_1316,
    ],
    edges: 0x0046_575f,
    ink: 0x00e4_ecef,
    rect: 0x00a3_b4bc,
    door: 0x006c_b8ff,
    opening: 0x00ff_a04d,
};

/// The widths of the lines, in pixels of the screen.
pub(crate) const EDGE_PX: f64 = 0.6;
pub(crate) const WALL_PX: f64 = 1.3;
pub(crate) const RECT_PX: f64 = 1.0;
pub(crate) const ZERO_PX: f64 = 1.6;
pub(crate) const BAR_PX: f64 = 5.0;
pub(crate) const INNER_BAR_PX: f64 = 3.0;
pub(crate) const TICK_PX: f64 = 1.5;
pub(crate) const ARROW_PX: f64 = 2.0;

/// The length of a dash and of the gap after it, in pixels of the screen.
pub(crate) const RECT_DASH: (f64, f64) = (5.0, 4.0);
pub(crate) const OPENING_DASH: (f64, f64) = (3.0, 2.0);

/// The style of the SVG: the light colours, and the dark ones for a browser that asks for them.
pub(super) fn css() -> String {
    let Colours {
        ground,
        floors: [l0, l1, l2, l3, l4],
        edges,
        ink,
        rect,
        door,
        opening,
    } = LIGHT;
    let dark = DARK;
    let [d0, d1, d2, d3, d4] = dark.floors;
    let (rect_on, rect_off) = RECT_DASH;
    let (opening_on, opening_off) = OPENING_DASH;
    // CSS as it is usually written, without the zero before the point
    let edge_px = EDGE_PX.to_string();
    let edge_px = edge_px.trim_start_matches('0');
    format!(
        "\
.plan path {{ fill: none; vector-effect: non-scaling-stroke; }}
.plan .ground {{ fill: #{ground:06x}; }}
.plan .floor.l0 {{ fill: #{l0:06x}; }}
.plan .floor.l1 {{ fill: #{l1:06x}; }}
.plan .floor.l2 {{ fill: #{l2:06x}; }}
.plan .floor.l3 {{ fill: #{l3:06x}; }}
.plan .floor.l4 {{ fill: #{l4:06x}; }}
.plan .edges {{ stroke: #{edges:06x}; stroke-width: {edge_px}px; }}
.plan .walls {{ stroke: #{ink:06x}; stroke-width: {WALL_PX}px; }}
.plan .rect {{ stroke: #{rect:06x}; stroke-width: {RECT_PX}px; stroke-dasharray: {rect_on} {rect_off}; }}
.plan .zero {{ stroke: #{ink:06x}; stroke-width: {ZERO_PX}px; }}
.plan .bar {{ stroke-width: {BAR_PX}px; }}
.plan .arrow {{ stroke-width: {ARROW_PX}px; }}
.plan .opening .bar {{ stroke-dasharray: {opening_on} {opening_off}; }}
.plan .inner .bar {{ stroke-width: {INNER_BAR_PX}px; }}
.plan .inner .tick {{ stroke-width: {TICK_PX}px; }}
.plan .door .bar, .plan .door .arrow {{ stroke: #{door:06x}; }}
.plan .door .arrow {{ fill: #{door:06x}; }}
.plan .opening .bar, .plan .opening .arrow {{ stroke: #{opening:06x}; }}
.plan .opening .arrow {{ fill: #{ground:06x}; }}
.plan .inner .bar, .plan .inner .tick {{ stroke: #{ink:06x}; }}
.plan text {{ font: 600 96px sans-serif; text-anchor: middle; paint-order: stroke; stroke: #{ground:06x}; stroke-width: 25px; }}
.plan .door text {{ fill: #{door:06x}; }}
.plan .opening text {{ fill: #{opening:06x}; }}
@media (prefers-color-scheme: dark) {{
.plan .ground {{ fill: #{:06x}; }}
.plan .floor.l0 {{ fill: #{d0:06x}; }}
.plan .floor.l1 {{ fill: #{d1:06x}; }}
.plan .floor.l2 {{ fill: #{d2:06x}; }}
.plan .floor.l3 {{ fill: #{d3:06x}; }}
.plan .floor.l4 {{ fill: #{d4:06x}; }}
.plan .edges {{ stroke: #{:06x}; }}
.plan .walls, .plan .zero, .plan .inner .bar, .plan .inner .tick {{ stroke: #{:06x}; }}
.plan .rect {{ stroke: #{:06x}; }}
.plan .door .bar, .plan .door .arrow {{ stroke: #{:06x}; }}
.plan .door .arrow, .plan .door text {{ fill: #{:06x}; }}
.plan .opening .bar, .plan .opening .arrow {{ stroke: #{:06x}; }}
.plan .opening .arrow {{ fill: #{:06x}; }}
.plan text {{ stroke: #{:06x}; }}
.plan .opening text {{ fill: #{:06x}; }}
}}
",
        dark.ground,
        dark.edges,
        dark.ink,
        dark.rect,
        dark.door,
        dark.door,
        dark.opening,
        dark.ground,
        dark.ground,
        dark.opening,
    )
}
