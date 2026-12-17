//! HOW LIKELY A SURFACE IS what its facets are of (rfc/0003-fit-uncertainty.md, 3.5): a level, read from the evidence by the
//! rules below. Each kind has its own numbers and its own word on few places, so that one kind's can be changed without
//! the others'. Numbers only: what needs the mesh is measured before (fit_ng::seen_in) or tested by the walk.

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

// ── The rules, kind by kind ─────────────────────────────────────────────────────────────────────────────────────────

/// What the places along a curvature must come to for a level, at least. Round a circle, 3 places lie on one whatever
/// they are of: 5 are two past them, 13 ten. A short arc fixes its curve's radius poorly however many points lie on it
/// (its sagitta, the radius's only witness, goes as the arc's square).
struct Bar {
    /// The effective places, evenly spread ones.
    places: f64,
    /// The arc they span, degrees.
    arc: f64,
}

/// A curved kind's bars.
struct Rules {
    highly_likely: Bar,
    likely: Bar,
}

const CYLINDER: Rules = Rules { highly_likely: Bar { places: 13.0, arc: 10.0 }, likely: Bar { places: 5.0, arc: 1.0 } };
const CONE: Rules = Rules { highly_likely: Bar { places: 13.0, arc: 10.0 }, likely: Bar { places: 5.0, arc: 1.0 } };
const SPHERE: Rules = Rules { highly_likely: Bar { places: 13.0, arc: 10.0 }, likely: Bar { places: 5.0, arc: 1.0 } };
const TORUS: Rules = Rules { highly_likely: Bar { places: 13.0, arc: 10.0 }, likely: Bar { places: 5.0, arc: 1.0 } };

/// The least taper (Seen::Cone) a cone shows itself by: one whose radius changes less over its facets, against how far they
/// lie off it, may as well be a cylinder, however well they fix it round its axis.
const CONE_TAPER: f64 = 3.0;

/// A plane's facets to be likely, at least: a curve's facets are flat by twos, and a few lie near one plane.
const PLANE_LIKELY: usize = 6;
/// And to be highly likely; one with a right-angled corner counts for two here.
const PLANE_HIGHLY_LIKELY: usize = 10;

/// The effective count of three places whose two gaps are within a fifth of each other (3 when equal).
const EVEN_THREE: f64 = 2.98;

/// The level of a surface of `kind` on the evidence `e`: by its places where they fix it, by the kind where they don't.
pub fn certainty(kind: Kind, e: &Evidence) -> Certainty {
    match kind {
        Kind::Plane => plane(&e.seen),
        Kind::Cylinder => CYLINDER.level(e, e.proven || not_three_uneven(&e.seen)),
        // facets that taper in a row, turning one way: the half angle is open, hardly the kind. Without the taper, the kind
        Kind::Cone => CONE.level(e, true).min(if tapers(&e.seen) { Certainty::HighlyLikely } else { Certainty::Possible }),
        // a sphere passes close to any small patch curved one way: possible only with its shape seen
        Kind::Sphere => SPHERE.level(e, e.proven),
        // a torus has the most freedom, and holds any few facets: possible only with its shape seen
        Kind::Torus => TORUS.level(e, e.proven),
    }
}

/// Flat facets are a plane's or a curve's few: possible on however few. With a corner off it, it is no exact plane, and
/// never more than likely, however many its facets.
fn plane(seen: &Seen) -> Certainty {
    let Seen::Plane { facets, right, off } = *seen else { return Certainty::Possible };
    let worth = if right { 2 * facets } else { facets };
    if facets < PLANE_LIKELY {
        Certainty::Possible
    } else if worth >= PLANE_HIGHLY_LIKELY && !off {
        Certainty::HighlyLikely
    } else {
        Certainty::Likely
    }
}

/// Three rulings lie on some cylinder whatever they are of. Evenly spaced they are a curve cut in two, its radius open,
/// hardly its kind; unevenly, as likely a flat strip and the first of a curve beside it.
fn not_three_uneven(seen: &Seen) -> bool {
    let places = seen.places();
    places.count > 3 || places.n_eff >= EVEN_THREE
}

/// Whether a cone's facets show its taper.
fn tapers(seen: &Seen) -> bool {
    matches!(seen, Seen::Cone { taper, .. } if *taper >= CONE_TAPER)
}

impl Rules {
    /// The level on the evidence `e`; on too few places to fix the surface, possible when `open` (its kind is hardly in
    /// doubt, only its shape).
    fn level(&self, e: &Evidence, open: bool) -> Certainty {
        if self.highly_likely.met(&e.seen) {
            Certainty::HighlyLikely
        } else if self.likely.met(&e.seen) {
            Certainty::Likely
        } else if open {
            Certainty::Possible
        } else {
            Certainty::VeryUnlikely
        }
    }
}

impl Bar {
    /// Whether what is seen comes to it: both ways for a torus, or its shape is open.
    fn met(&self, seen: &Seen) -> bool {
        let on = |p: &Places| p.n_eff >= self.places && p.arc >= self.arc;
        match seen {
            Seen::Nothing | Seen::Plane { .. } => false,
            Seen::Curve(p) | Seen::Cone { round: p, .. } => on(p),
            Seen::Torus { axis, tube } => on(axis) && on(tube),
        }
    }
}

// ── What the walk makes of it ───────────────────────────────────────────────────────────────────────────────────────

/// Whether what is seen of a surface of `kind` fixes its shape.
fn fixed(kind: Kind, seen: &Seen) -> bool {
    match kind {
        // one facet fixes its plane: what is open on few is whether they are a plane's
        Kind::Plane => matches!(seen, Seen::Plane { .. }),
        Kind::Cylinder => CYLINDER.likely.met(seen),
        Kind::Cone => CONE.likely.met(seen),
        Kind::Sphere => SPHERE.likely.met(seen),
        Kind::Torus => TORUS.likely.met(seen),
    }
}

/// How many times its fit's deviation a surface of `kind` may hold a facet off it, by what is seen of it alone. One its
/// facets fix holds little more than they show; one they leave open was fitted too close to few facets, the true one
/// lying farther off them.
pub fn hold_times(kind: Kind, seen: &Seen) -> f64 {
    if fixed(kind, seen) { 1.5 } else { 30.0 }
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

#[cfg(test)]
mod tests {
    use super::{Certainty::*, Evidence, Kind, Places, Seen, certainty, hold_times};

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
                    if kind == Kind::Cone {
                        return level(Seen::Cone { round: p, taper: 3.0 });
                    }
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

    /// A cone whose radius hardly changes over its facets, against how far they lie off it, is possible at most, however
    /// well they fix it round its axis, and holds them as near all the same.
    #[test]
    fn a_cone_without_its_taper_is_only_possible() {
        let seen = |taper| Seen::Cone { round: Places { count: 40, n_eff: 40.0, arc: 360.0 }, taper };
        let at = |taper| certainty(Kind::Cone, &Evidence { seen: seen(taper), proven: true });
        assert_eq!([at(0.0), at(2.9), at(f64::NAN), at(3.0), at(1e3)], [Possible, Possible, Possible, HighlyLikely, HighlyLikely]);
        assert_eq!(hold_times(Kind::Cone, &seen(0.0)), 1.5);
    }

    /// A plane by its facets, one with a right-angled corner worth two; off its corners never highly likely.
    #[test]
    fn a_plane_is_likely_by_its_facets() {
        let at = |facets, right, off| certainty(Kind::Plane, &Evidence { seen: Seen::Plane { facets, right, off }, proven: true });
        assert_eq!([at(1, false, false), at(5, false, false), at(6, false, false)], [Possible, Possible, Likely]);
        assert_eq!([at(9, false, false), at(10, false, false)], [Likely, HighlyLikely]);
        assert_eq!([at(1, true, false), at(5, true, false), at(6, true, false)], [Possible, Possible, HighlyLikely]);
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

    /// How far off a surface may hold a facet goes by what is seen of it: near where that fixes it, far where not.
    #[test]
    fn a_surface_its_facets_fix_holds_them_near() {
        let on = |n_eff: f64, arc| Places { count: n_eff as usize, n_eff, arc };
        for kind in [Kind::Cylinder, Kind::Cone, Kind::Sphere] {
            let at = |n_eff, arc| hold_times(kind, &Seen::Curve(on(n_eff, arc)));
            assert_eq!([at(5.0, 1.0), at(4.9, 90.0), at(40.0, 0.9)], [1.5, 30.0, 30.0], "{kind:?}");
        }
        let torus = |axis, tube| hold_times(Kind::Torus, &Seen::Torus { axis, tube });
        assert_eq!([torus(on(5.0, 1.0), on(5.0, 1.0)), torus(on(4.9, 90.0), on(40.0, 90.0))], [1.5, 30.0]);
        let plane = |facets| hold_times(Kind::Plane, &Seen::Plane { facets, right: false, off: true });
        assert_eq!([plane(2), plane(1)], [1.5, 1.5]);
    }
}
