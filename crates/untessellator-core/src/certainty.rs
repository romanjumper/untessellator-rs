//! HOW LIKELY A SURFACE IS what its facets are of (rfc/0003-fit-uncertainty.md, 3.5): a level, read from the evidence by a
//! rule of each kind's own, so that one kind's can be changed without the others'. The NG walk decides by the level
//! alone; the numbers behind it (the places along the curvature, U) are for these rules.

use super::fit_ng::Uncertainty;
use super::surface::Kind;

/// How likely a surface is the one its facets are of, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Certainty {
    /// Its facets would lie as well on many others, of other kinds too: never the answer.
    VeryUnlikely,
    /// It holds its facets, but they leave its shape open: the answer only where nothing likelier is.
    Possible,
    /// Its facets fix its shape.
    Likely,
    /// They fix it many times over.
    HighlyLikely,
}

/// What a surface's facets show of it.
#[derive(Clone, Copy, Debug)]
pub struct Evidence {
    /// How well their places along its curvature fix it.
    pub unc: Uncertainty,
    /// Whether its shape shows in them: its profile circle and its largest arc.
    pub proven: bool,
}

/// The level of a surface of `kind` on the evidence `e`: by its places where they fix it, by the kind where they don't.
pub fn certainty(kind: Kind, e: &Evidence) -> Certainty {
    match kind {
        Kind::Plane => plane(e),
        Kind::Cylinder => cylinder(e),
        Kind::Cone => cone(e),
        Kind::Sphere => sphere(e),
        Kind::Torus => torus(e),
    }
}

/// U at most this: ten places or so past the least that fix the curve, evenly spread.
const MANY_PLACES_U: f64 = 0.1;
/// U at most this: two places past them.
const PLACES_U: f64 = 0.5;

/// The effective count of three places whose two gaps are within a fifth of each other (3 when equal).
const EVEN_THREE: f64 = 2.98;

/// How many times its fit's deviation a surface so likely may hold a facet off it. One its facets fix holds little more
/// than they show; one they leave open was fitted too close to few facets, the true one lying farther off them.
pub fn hold_times(level: Certainty) -> f64 {
    match level {
        Certainty::HighlyLikely | Certainty::Likely => 1.5,
        Certainty::Possible | Certainty::VeryUnlikely => 30.0,
    }
}

/// The level the places along the curvature give by themselves; None: too few to fix it.
fn by_places(e: &Evidence) -> Option<Certainty> {
    if e.unc.u <= MANY_PLACES_U {
        Some(Certainty::HighlyLikely)
    } else if e.unc.u <= PLACES_U {
        Some(Certainty::Likely)
    } else {
        None
    }
}

/// Flat facets are a plane's or a curve's few: possible on however few.
fn plane(e: &Evidence) -> Certainty {
    by_places(e).unwrap_or(Certainty::Possible)
}

/// Three rulings lie on some cylinder whatever they are of. Evenly spaced they are a curve cut in two, its radius open,
/// hardly its kind; unevenly, as likely a flat strip and the first of a curve beside it.
fn cylinder(e: &Evidence) -> Certainty {
    let shown = e.proven || e.unc.places > 3 || e.unc.n_eff >= EVEN_THREE;
    by_places(e).unwrap_or(if shown { Certainty::Possible } else { Certainty::VeryUnlikely })
}

/// Facets that taper in a row, turning one way: the half angle is open, hardly the kind.
fn cone(e: &Evidence) -> Certainty {
    by_places(e).unwrap_or(Certainty::Possible)
}

/// A sphere passes close to any small patch curved one way: possible only with its shape seen.
fn sphere(e: &Evidence) -> Certainty {
    by_places(e).unwrap_or(if e.proven { Certainty::Possible } else { Certainty::VeryUnlikely })
}

/// A torus has the most freedom, and holds any few facets: possible only with its shape seen.
fn torus(e: &Evidence) -> Certainty {
    by_places(e).unwrap_or(if e.proven { Certainty::Possible } else { Certainty::VeryUnlikely })
}

#[cfg(test)]
mod tests {
    use super::{Certainty::*, Evidence, Kind, Uncertainty, certainty};

    /// Three places with even gaps are a cylinder's at least possibly, with uneven ones not; a fourth, or its proof, is
    /// enough whatever the gaps.
    #[test]
    fn three_uneven_places_show_no_cylinder() {
        let at = |n_eff, places, proven| certainty(Kind::Cylinder, &Evidence { unc: Uncertainty { u: 1.0, n_eff, places }, proven });
        assert_eq!([at(3.0, 3, false), at(2.97, 3, false), at(2.5, 3, false)], [Possible, VeryUnlikely, VeryUnlikely]);
        assert_eq!([at(2.5, 4, false), at(2.5, 3, true)], [Possible, Possible]);
    }

    #[test]
    fn enough_places_make_any_kind_likely_proven_or_not() {
        for kind in [Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus] {
            for proven in [false, true] {
                let at = |u: f64| certainty(kind, &Evidence { unc: Uncertainty { u, n_eff: 0.0, places: 0 }, proven });
                assert_eq!([at(0.0), at(0.1), at(0.11), at(0.5)], [HighlyLikely, HighlyLikely, Likely, Likely], "{kind:?}");
                assert!(at(0.51) < Likely && at(1.0) < Likely, "{kind:?}");
            }
        }
    }

    #[test]
    fn on_too_few_places_each_kind_has_its_own_level() {
        let at = |kind, proven| certainty(kind, &Evidence { unc: Uncertainty::UNKNOWN, proven });
        for kind in [Kind::Plane, Kind::Cone] {
            assert_eq!(at(kind, false), Possible, "{kind:?}");
        }
        for kind in [Kind::Cylinder, Kind::Sphere, Kind::Torus] {
            assert_eq!((at(kind, false), at(kind, true)), (VeryUnlikely, Possible), "{kind:?}");
        }
    }
}
