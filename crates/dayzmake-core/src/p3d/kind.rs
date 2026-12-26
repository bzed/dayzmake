//! The kind of a LOD, from its resolution number.

use super::LOD;

/// The numbers of the named LODs, with their kind and their well known name.
pub(super) const NAMED: &[(f32, LodKind, &str)] = &[
    (1.0e3, LodKind::ViewGunner, "View - Gunner"),
    (1.1e3, LodKind::ViewPilot, "View - Pilot"),
    (1.2e3, LodKind::ViewCargo, "View - Cargo"),
    (1.0e4, LodKind::ShadowVolume, "Shadow Volume"),
    (1.0e13, LodKind::Geometry, "Geometry"),
    (1.0e15, LodKind::Memory, "Memory"),
    (2.0e15, LodKind::LandContact, "Land Contact"),
    (3.0e15, LodKind::Roadway, "Roadway"),
    (4.0e15, LodKind::Paths, "Paths"),
    (5.0e15, LodKind::HitPoints, "Hit-points"),
    (6.0e15, LodKind::ViewGeometry, "View Geometry"),
    (7.0e15, LodKind::FireGeometry, "Fire Geometry"),
];

/// A name that is compared with the names of the LODs: lower case, without space, `-` and `_`.
pub(super) fn normalised(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// The entry of [`NAMED`] whose number is within 1/10000 of `resolution`.
pub(super) fn named(resolution: f32) -> Option<&'static (f32, LodKind, &'static str)> {
    NAMED
        .iter()
        .find(|(r, ..)| (resolution - r).abs() <= r * 1e-4)
}

/// What a LOD is for. The resolution number of the LOD selects the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum LodKind {
    /// A visual LOD: a number from 0 to below 1000.
    Visual,
    /// The view of the gunner: 1000.
    ViewGunner,
    /// The view of the pilot: 1100.
    ViewPilot,
    /// The view of the cargo: 1200.
    ViewCargo,
    /// A shadow volume: a number from 1e4 to below 2e4.
    ShadowVolume,
    /// Geometry: 1e13.
    Geometry,
    /// Memory: 1e15.
    Memory,
    /// Land Contact: 2e15.
    LandContact,
    /// Roadway: 3e15.
    Roadway,
    /// Paths: 4e15.
    Paths,
    /// Hit-points: 5e15.
    HitPoints,
    /// View Geometry: 6e15.
    ViewGeometry,
    /// Fire Geometry: 7e15.
    FireGeometry,
}

impl LodKind {
    /// The kind of the LOD with this resolution number, or `None` for a number with no kind.
    ///
    /// A number within 1/10000 of the number of a named LOD has the kind of that LOD. This is also
    /// true for a number in the range of the visual LODs: 999.95 is [`LodKind::ViewGunner`].
    #[must_use]
    pub fn of(resolution: f32) -> Option<LodKind> {
        if let Some(&(_, kind, _)) = named(resolution) {
            Some(kind)
        } else if (0.0..1.0e3).contains(&resolution) {
            Some(LodKind::Visual)
        } else if (1.0e4..2.0e4).contains(&resolution) {
            Some(LodKind::ShadowVolume)
        } else {
            None
        }
    }

    /// Whether this is a collision LOD: Geometry, View Geometry or Fire Geometry.
    #[must_use]
    pub fn is_collision(self) -> bool {
        matches!(
            self,
            LodKind::Geometry | LodKind::ViewGeometry | LodKind::FireGeometry
        )
    }

    /// The kind with this name, or `None` for a name that is no kind.
    ///
    /// The method accepts `visual` and the names of the named LODs (`Geometry`, `View - Pilot`,
    /// `Shadow Volume`, ...), without regard to case. A space, `-` and `_` are equal, so
    /// `view-geometry` and `FIRE_GEOMETRY` give [`LodKind::ViewGeometry`] and
    /// [`LodKind::FireGeometry`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<LodKind> {
        let wanted = normalised(name);
        if wanted == "visual" {
            return Some(LodKind::Visual);
        }
        NAMED
            .iter()
            .find(|(_, _, well_known)| normalised(well_known) == wanted)
            .map(|&(_, kind, _)| kind)
    }

    /// The number of the named LOD of this kind, or `None` for a kind that has many numbers.
    ///
    /// The visual LODs are numbered from 0 and the shadow volumes from 1e4, so these two kinds
    /// have no one number.
    #[must_use]
    pub fn resolution(self) -> Option<f32> {
        if matches!(self, LodKind::Visual | LodKind::ShadowVolume) {
            return None;
        }
        NAMED
            .iter()
            .find(|(_, kind, _)| *kind == self)
            .map(|&(resolution, _, _)| resolution)
    }
}

impl LOD {
    /// The kind of this LOD, see [`LodKind::of`].
    #[must_use]
    pub fn kind(&self) -> Option<LodKind> {
        LodKind::of(self.resolution)
    }
}
