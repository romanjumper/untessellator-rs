//! HOW LIKELY A SURFACE IS what its facets are of (rfc/0003-fit-uncertainty.md, 3.5): a level, read from the evidence by a
//! rule of each kind's own, so that one kind's can be changed without the others'. The NG walk decides by the
//! level; the numbers behind it (the places along the curvature, the arc they span) are for these rules.

use super::fit_ng::{Places, Seen};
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
    /// Their places along its curvature (a plane's: the facets themselves).
    pub seen: Seen,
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

/// Round a circle, 3 places lie on one whatever they are of. This many (effective, evenly spread) fix it: two past them.
const PLACES: f64 = 5.0;
/// ... and this many fix it many times over: ten past them.
const MANY_PLACES: f64 = 13.0;
/// The least arc they span for it, degrees: a short arc fixes its curve's radius poorly however many points lie on it (its
/// sagitta, the radius's only witness, goes as the arc's square).
const ARC: f64 = 1.0;
/// ... and many times over.
const LONG_ARC: f64 = 10.0;
/// A plane's facets that fix it, and that do many times over; one with a right-angled corner counts for two.
const FACETS: usize = 2;
const MANY_FACETS: usize = 10;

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

/// How much a facet's unlikeness to its neighbour puts it off in following (Walk::cost), by how likely the surface is: one
/// its facets barely fix is no reason alone to step onto another faceting, one they fix is.
pub fn unlike_weight(level: Certainty) -> f64 {
    match level {
        Certainty::HighlyLikely => 0.1,
        Certainty::Likely => 0.5,
        Certainty::Possible | Certainty::VeryUnlikely => 1.0,
    }
}

/// The level the places along one curvature give by themselves; None: too few to fix it, or on too short an arc.
fn by_places(p: &Places) -> Option<Certainty> {
    if p.n_eff >= MANY_PLACES && p.arc >= LONG_ARC {
        Some(Certainty::HighlyLikely)
    } else if p.n_eff >= PLACES && p.arc >= ARC {
        Some(Certainty::Likely)
    } else {
        None
    }
}

/// The level what is seen of the surface gives by itself; None: too little to fix it.
fn by_seen(seen: &Seen) -> Option<Certainty> {
    match seen {
        Seen::Nothing => None,
        // no exact plane: never more than likely, however many its facets
        Seen::Plane { off: true, .. } => Some(Certainty::Likely),
        Seen::Plane { facets, right, .. } => match facets * if *right { 2 } else { 1 } {
            MANY_FACETS.. => Some(Certainty::HighlyLikely),
            FACETS.. => Some(Certainty::Likely),
            _ => None,
        },
        Seen::Curve(p) => by_places(p),
        // both ways, or its shape is open
        Seen::Torus { axis, tube } => Some(by_places(axis)?.min(by_places(tube)?)),
    }
}

/// Flat facets are a plane's or a curve's few: possible on however few.
fn plane(e: &Evidence) -> Certainty {
    by_seen(&e.seen).unwrap_or(Certainty::Possible)
}

/// Three rulings lie on some cylinder whatever they are of. Evenly spaced they are a curve cut in two, its radius open,
/// hardly its kind; unevenly, as likely a flat strip and the first of a curve beside it.
fn cylinder(e: &Evidence) -> Certainty {
    let places = e.seen.places();
    let shown = e.proven || places.count > 3 || places.n_eff >= EVEN_THREE;
    by_seen(&e.seen).unwrap_or(if shown { Certainty::Possible } else { Certainty::VeryUnlikely })
}

/// Facets that taper in a row, turning one way: the half angle is open, hardly the kind.
fn cone(e: &Evidence) -> Certainty {
    by_seen(&e.seen).unwrap_or(Certainty::Possible)
}

/// A sphere passes close to any small patch curved one way: possible only with its shape seen.
fn sphere(e: &Evidence) -> Certainty {
    by_seen(&e.seen).unwrap_or(if e.proven { Certainty::Possible } else { Certainty::VeryUnlikely })
}

/// A torus has the most freedom, and holds any few facets: possible only with its shape seen.
fn torus(e: &Evidence) -> Certainty {
    by_seen(&e.seen).unwrap_or(if e.proven { Certainty::Possible } else { Certainty::VeryUnlikely })
}

#[cfg(test)]
mod tests {
    use super::{Certainty::*, Evidence, Kind, Places, Seen, certainty};

    const KINDS: [Kind; 5] = [Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus];

    /// Three places with even gaps are a cylinder's at least possibly, with uneven ones not; a fourth, or its proof, is
    /// enough whatever the gaps.
    #[test]
    fn three_uneven_places_show_no_cylinder() {
        let at = |n_eff, count, proven| certainty(Kind::Cylinder, &Evidence { seen: Seen::Curve(Places { count, n_eff, arc: 60.0 }), proven });
        assert_eq!([at(3.0, 3, false), at(2.97, 3, false), at(2.5, 3, false)], [Possible, VeryUnlikely, VeryUnlikely]);
        assert_eq!([at(2.5, 4, false), at(2.5, 3, true)], [Possible, Possible]);
    }

    /// Places enough, on an arc long enough: likely, or highly, proven or not; a torus by the worse of its two ways.
    #[test]
    fn enough_places_make_any_curved_kind_likely_proven_or_not() {
        let on = |n_eff: f64, arc| Places { count: n_eff as usize, n_eff, arc };
        for kind in KINDS.into_iter().filter(|&k| k != Kind::Plane) {
            for proven in [false, true] {
                let at = |n_eff, arc| {
                    let (p, full) = (on(n_eff, arc), on(40.0, 360.0));
                    let level = |seen| certainty(kind, &Evidence { seen, proven });
                    if kind != Kind::Torus {
                        return level(Seen::Curve(p));
                    }
                    let (axis, tube) = (level(Seen::Torus { axis: p, tube: full }), level(Seen::Torus { axis: full, tube: p }));
                    assert_eq!(axis, tube);
                    axis
                };
                assert_eq!([at(13.0, 10.0), at(12.9, 10.0), at(13.0, 9.9), at(5.0, 1.0)], [HighlyLikely, Likely, Likely, Likely], "{kind:?}");
                assert!(at(4.9, 90.0) < Likely && at(40.0, 0.9) < Likely, "{kind:?}");
            }
        }
    }

    /// A plane by its facets, one with a right-angled corner worth two; off its corners never highly likely.
    #[test]
    fn a_plane_is_likely_by_its_facets() {
        let at = |facets, right, off| certainty(Kind::Plane, &Evidence { seen: Seen::Plane { facets, right, off }, proven: true });
        assert_eq!([at(1, false, false), at(2, false, false), at(9, false, false), at(10, false, false)], [Possible, Likely, Likely, HighlyLikely]);
        assert_eq!([at(1, true, false), at(4, true, false), at(5, true, false)], [Likely, Likely, HighlyLikely]);
        assert_eq!(at(50, true, true), Likely);
    }

    #[test]
    fn on_too_few_places_each_kind_has_its_own_level() {
        let at = |kind, proven| certainty(kind, &Evidence { seen: Seen::Nothing, proven });
        for kind in [Kind::Plane, Kind::Cone] {
            assert_eq!(at(kind, false), Possible, "{kind:?}");
        }
        for kind in [Kind::Cylinder, Kind::Sphere, Kind::Torus] {
            assert_eq!((at(kind, false), at(kind, true)), (VeryUnlikely, Possible), "{kind:?}");
        }
    }
}
