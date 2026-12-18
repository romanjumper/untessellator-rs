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

/// A plane's facets to be likely, at least: one lies on its own plane whatever it is of, two show a flat face.
const PLANE_LIKELY: usize = 2;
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
        // a sphere passes close to any small patch curved one way: possible only with its shape seen; through any band between two
        // rings of corners, however many its places round it: at most possible on one strip
        Kind::Sphere => SPHERE.level(e, e.proven).min(if matches!(e.seen, Seen::Sphere { strip: true, .. }) {
            Certainty::Possible
        } else {
            Certainty::HighlyLikely
        }),
        // a torus has the most freedom, and holds any few facets: possible only with its shape seen
        Kind::Torus => torus(e),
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

/// A torus's tube is cut in few steps where it is a small rounding, its places there never many. Its proof stands for them: three
/// rings alone prove one only in even steps, over a quarter turn at most, where no simpler kind passes through them
/// (proof_ng::profile_seen). So proven, and fixed round its axis by its places, it is likely.
fn torus(e: &Evidence) -> Certainty {
    let level = TORUS.level(e, e.proven);
    let round = matches!(&e.seen, Seen::Torus { axis, .. } if TORUS.likely.by(axis));
    if e.proven && round { level.max(Certainty::Likely) } else { level }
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
        match seen {
            Seen::Nothing | Seen::Plane { .. } => false,
            Seen::Curve(p) | Seen::Cone { round: p, .. } | Seen::Sphere { along: p, .. } => self.by(p),
            Seen::Torus { axis, tube } => self.by(axis) && self.by(tube),
        }
    }

    /// Whether the places `p` along one curvature come to it.
    fn by(&self, p: &Places) -> bool {
        p.n_eff >= self.places && p.arc >= self.arc
    }
}

// ── What the walk makes of it ───────────────────────────────────────────────────────────────────────────────────────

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

    /// Places enough, on an arc long enough: likely, or highly, proven or not; a torus by the worse of its two ways
    /// (a proven one's tube apart: a_proven_torus_is_likely_on_few_places_of_its_tube).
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
                    assert_eq!(axis, if proven { tube.min(axis) } else { tube });
                    axis
                };
                assert_eq!([at(13.0, 10.0), at(12.9, 10.0), at(13.0, 9.9), at(5.0, 1.0)], [HighlyLikely, Likely, Likely, Likely], "{kind:?}");
                assert!(at(4.9, 90.0) < Likely && at(40.0, 0.9) < Likely, "{kind:?}");
            }
        }
    }

    /// A small rounding's torus, its tube cut in two steps: likely once proven, where its places fix it round its axis, and never
    /// highly; not proven, or on a short arc or few places round its axis, as before.
    #[test]
    fn a_proven_torus_is_likely_on_few_places_of_its_tube() {
        let at = |round: (f64, f64), proven| {
            let on = |(n_eff, arc): (f64, f64)| Places { count: n_eff as usize, n_eff, arc };
            certainty(Kind::Torus, &Evidence { seen: Seen::Torus { axis: on(round), tube: on((2.0, 90.0)) }, proven })
        };
        assert_eq!([at((112.0, 360.0), true), at((5.0, 1.0), true)], [Likely, Likely]);
        assert_eq!([at((112.0, 360.0), false), at((4.9, 90.0), true), at((40.0, 0.9), true)], [VeryUnlikely, Possible, Possible]);
    }

    /// A sphere on one strip of facets is possible at most, however many its places along it; on more, by its places as before.
    #[test]
    fn a_sphere_on_one_strip_is_possible_at_most() {
        let along = Places { count: 112, n_eff: 112.0, arc: 95.0 };
        let at = |strip, proven| certainty(Kind::Sphere, &Evidence { seen: Seen::Sphere { along, strip }, proven });
        assert_eq!([at(true, true), at(true, false), at(false, true), at(false, false)], [Possible, Possible, HighlyLikely, HighlyLikely]);
    }

    /// A cone whose radius hardly changes over its facets, against how far they lie off it, is possible at most, however
    /// well they fix it round its axis.
    #[test]
    fn a_cone_without_its_taper_is_only_possible() {
        let seen = |taper| Seen::Cone { round: Places { count: 40, n_eff: 40.0, arc: 360.0 }, taper };
        let at = |taper| certainty(Kind::Cone, &Evidence { seen: seen(taper), proven: true });
        assert_eq!([at(0.0), at(2.9), at(f64::NAN), at(3.0), at(1e3)], [Possible, Possible, Possible, HighlyLikely, HighlyLikely]);
    }

    /// A plane by its facets, one with a right-angled corner worth two; off its corners never highly likely.
    #[test]
    fn a_plane_is_likely_by_its_facets() {
        let at = |facets, right, off| certainty(Kind::Plane, &Evidence { seen: Seen::Plane { facets, right, off }, proven: true });
        assert_eq!([at(1, false, false), at(2, false, false)], [Possible, Likely]);
        assert_eq!([at(9, false, false), at(10, false, false)], [Likely, HighlyLikely]);
        assert_eq!([at(1, true, false), at(4, true, false), at(5, true, false)], [Possible, Likely, HighlyLikely]);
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
