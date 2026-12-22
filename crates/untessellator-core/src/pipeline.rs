//! THE FLOW: from a mesh to its measured painting, every step in order ([`untessellate`]). Each step is one call,
//! numbered as the step log numbers it: the watch's `progress` is told each step as it ends ([`Progress::Step`]: what
//! it did, and how long it took by the caller's clock when the watch has one, [`Watch::with_clock`]). The painter's
//! own stages (step 4) are numbered on inside painting.rs (`4.1` ..), each pass of its game too (`4.2.<pass>`).
//!
//! 1. The tolerances read from the mesh's bends, each the caller did not give (bends.rs).
//! 2. The tolerance game, unless the point tolerance was given: both widened while trial regions hold more
//!    (painting::calibrate).
//! 3. A solid asked for: the mesh checked as one, refused when it is none (brep.rs).
//! 4. The regions: each a surface and the facets it holds (painting::surfaces_set).
//! 5. The painting: each facet given to one group (painting::painted).
//! 6. The measurement: each group's deviation from its surface (measurements::measure).
//!
//! A solid of several bodies painted body by body ([`Options::bodies`]) has two steps more, round the others:
//!
//! 0. The bodies: each one's facets (brep::bodies), then a step a body (`0.1` ..) round its own steps 1 to 6, on
//!    its facets alone.
//! 7. The bodies' paintings joined into one of the whole mesh, and measured as one.
//!
//! The NG flow ([`Flow::Ng`]) keeps the steps and their numbers but plays no tolerance game (2) and reads its regions (4)
//! by the NG loop alone (painting::surfaces_ng), seeded from the facets grouped by likeness: no planes found first, no passes.
//!
//! [`Progress::Step`]: super::watch::Progress::Step

use super::bends::{self, Bends};
use super::brep::{Apart, Brep};
use super::measurements::{self, Deviation};
use super::mesh::Mesh;
use super::painting::{self, Region, Settings};
use super::painting::{Painted, type_counts};
use super::watch::{Error, Holder, Watch};

/// Which flow reads the regions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    /// The tolerance game, plane detection, then the game's passes (painting::surfaces_set).
    #[default]
    Classic,
    /// The NG walk from each facet no region has, the best group of facets alike first (painting::surfaces_ng). Experimental. Of the
    /// settings only the face tolerance and `overlap` count.
    Ng,
}

/// What the caller asks of the flow.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// The point tolerance (model units); None: read from the mesh (steps 1 and 2).
    pub tol: Option<f64>,
    /// How the regions are read; its `face_tol` the face tolerance, None: read from the mesh (step 1).
    pub settings: Settings,
    /// A solid is asked for: the mesh must be one (step 3).
    pub solid: bool,
    /// The flow that reads the regions.
    pub flow: Flow,
    /// Edges of the mesh no walk of the NG flow steps across (painting::Barriers, made for the mesh given); None: every
    /// edge is open. The classic flow reads none.
    pub barriers: Option<&'a painting::Barriers>,
    /// Each body of a solid of several painted on its own ([`untessellate`]): by default the mesh is painted whole.
    pub bodies: bool,
}

/// What the flow made.
pub struct Untessellated {
    /// The mesh, at the tolerance the flow settled on.
    pub mesh: Mesh,
    /// The settings the regions were read with (the face tolerance's floor the flow's).
    pub settings: Settings,
    /// The mesh's bends, when step 1 read them (a tolerance not given).
    pub bends: Option<Bends>,
    /// Too few chords of curves to read the tolerances from: step 1 read none.
    pub no_chords: bool,
    pub regions: Vec<Region>,
    pub painted: Painted,
    /// The painting measured. Of bodies painted apart, the bodies' own measurements put together: each group's and
    /// facet's deviation x its own body's diagonal and judged by its body's tolerance, the shares by the bodies'
    /// areas, the worst of the bodies' worst, the RMS of theirs by the area on surfaces.
    pub deviation: Deviation,
    /// The bodies painted apart ([`Options::bodies`]), in the solid's order; none when the mesh was painted whole.
    pub bodies: Vec<BodyPainted>,
}

/// One body of a solid of several, painted on its own: where it lies in the whole painting, and what it was painted
/// with.
pub struct BodyPainted {
    /// Its facets alone, the mesh it was painted as, at its own tolerance: facet `i` the whole mesh's `facets[i]`.
    pub mesh: Mesh,
    /// Its facets in the mesh, ascending.
    pub facets: Vec<usize>,
    /// Its own box's diagonal, which its tolerance is a fraction of.
    pub diagonal: f64,
    /// The point tolerance it was painted at (model units), and that x its diagonal.
    pub tol: f64,
    pub on_rel: f64,
    /// The settings its regions were read with (the face tolerance's floor the flow's, read from its own bends).
    pub settings: Settings,
    /// Its bends, when step 1 read them, and whether they had too few chords to read the tolerances from.
    pub bends: Option<Bends>,
    pub no_chords: bool,
    /// Its regions' place among the whole's, and its groups' (`Painted::groups`).
    pub regions: std::ops::Range<usize>,
    pub groups: std::ops::Range<usize>,
    /// Measured alone: its farthest painted corner and the RMS of its corners' distances, x its own diagonal, and the
    /// shares of its own area ([`Deviation`]'s).
    pub worst_rel: f64,
    pub rms_rel: f64,
    pub share: [f64; 4],
}

impl BodyPainted {
    /// Its tolerances as a reader says them.
    pub fn tolerances(&self) -> String {
        said(self.tol, self.on_rel, &self.settings)
    }
}

/// The tolerances as a reader says them.
pub fn tolerances(mesh: &Mesh, settings: &Settings) -> String {
    said(mesh.exact(), mesh.on_rel, settings)
}

fn said(exact: f64, on_rel: f64, settings: &Settings) -> String {
    let face = match (settings.face_tol, settings.face_floor) {
        (Some(f), _) => format!("{f:.3e}"),
        (None, Some(f)) => format!("each chord's own sag, at least {f:.3e}"),
        (None, None) => "each chord's own sag".to_string(),
    };
    format!("point {exact:.3e} ({on_rel:.1e} x the diagonal), face {face}")
}

/// THE FLOW (see the module): `mesh` painted as `options` asks, every step told to `watch`, every surface fitted
/// recorded in `trace`.
///
/// With [`Options::bodies`], a mesh that is a solid of several bodies (brep::bodies: the ones a solid built of it
/// has) is painted body by body (step 0): each body's facets a mesh of their own, taken through steps 1 to 6 with
/// its own diagonal, so its own tolerances, then the paintings joined into one of the whole mesh (step 7), the
/// groups numbered body after body and each judged by its own body's tolerance, x its own body's diagonal: a small
/// body beside a large one is painted and measured as the part it is. A mesh in one piece, of one body, or no
/// solid, is painted whole.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota; Error::Refused for a tolerance
/// the mesh cannot take, or ("no solid: ..") a solid asked of a mesh that is none.
pub fn untessellate(mesh: Mesh, options: &Options, watch: &Watch) -> Result<Untessellated, Error> {
    let mut solid = false;
    if options.bodies && !super::brep::in_one_piece(&mesh, watch) {
        watch.check()?;
        let told = super::brep::bodies_watched(&mesh, watch)?;
        solid = told.refused.is_none();
        if solid && told.count > 1 {
            return apart(mesh, &told, options, watch);
        }
    }
    whole(mesh, options, solid, watch)
}

/// The bytes a painting's groups and owners take, and the regions' facets.
fn painting_bytes(painted: &Painted, regions: &[Region]) -> usize {
    let groups: usize = painted.groups.iter().map(|g| size_of_val(g) + g.tris.len() * size_of::<usize>()).sum();
    let held: usize = regions.iter().map(|r| size_of_val(r) + (r.support.len() + r.cloud.len()) * size_of::<usize>()).sum();
    groups + painted.owner.len() * size_of::<i64>() + held
}

/// A solid's bodies painted one by one and their paintings joined ([`untessellate`]). `told`: the mesh's bodies,
/// several, of a solid.
fn apart(mut mesh: Mesh, told: &super::brep::Bodies, options: &Options, watch: &Watch) -> Result<Untessellated, Error> {
    // 0. The bodies: each one's facets
    let step = watch.begin("0", "bodies");
    let mut kept = watch.charge("the bodies painted apart");
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); told.count];
    for (t, &b) in watch.watched(told.of.iter().enumerate()) {
        if let Some(m) = members.get_mut(b) {
            m.push(t);
        }
    }
    let lists = |members: &[Vec<usize>]| members.iter().map(|m| size_of_val(m) + m.len() * size_of::<usize>()).sum::<usize>();
    if kept.set(mesh.bytes() + lists(&members)) {
        watch.check()?;
    }
    watch.check()?;
    step.done(|| {
        let sizes: Vec<String> = members.iter().take(8).map(|m| m.len().to_string()).collect();
        format!("{} bodies, of {}{} facets", members.len(), sizes.join(", "), if members.len() > 8 { ", .." } else { "" })
    });

    let mut regions: Vec<Region> = Vec::new();
    let mut painted = Painted { owner: vec![-1; mesh.count], ..Painted::default() };
    let mut bodies: Vec<BodyPainted> = Vec::with_capacity(members.len());
    let (mut widest, mut floor) = (0.0f64, None::<f64>);
    // the whole's measurement, put together of the bodies' own: its tables by corner and by facet
    let measured = mesh.count.saturating_mul(3 * size_of::<f32>() + size_of::<f64>());
    if kept.set(mesh.bytes() + lists(&members) + measured) {
        watch.check()?;
    }
    let mut deviation = Deviation {
        levels: vec![measurements::NO_LEVEL as f32; mesh.count * 3],
        triangle: vec![f64::NAN; mesh.count],
        groups: Vec::new(),
        share: [0.0; 4],
        worst_rel: 0.0,
        rms_rel: f64::NAN,
    };
    // the squares of the bodies' RMS summed by the area they are of, and that area
    let (mut sq, mut sq_area) = (0.0f64, 0.0f64);
    let area = |t: usize| mesh.areas.get(t).copied().unwrap_or(0.0);
    for (k, facets) in members.into_iter().enumerate() {
        let step = watch.begin(format!("0.{}", k + 1), "body");
        let mut positions: Vec<f64> = Vec::with_capacity(facets.len() * 9);
        for &t in watch.watched(&facets) {
            positions.extend_from_slice(mesh.positions.get(t * 9..t * 9 + 9).unwrap_or(&[]));
        }
        watch.check()?;
        let part = Mesh::new_watched(positions, watch)?;
        let barriers = match options.barriers {
            Some(b) => Some(b.within(&mesh, &part, &facets, watch)?),
            None => None,
        };
        // a tolerance given, where the body is too small to take it: the most it can
        let tol = options.tol.map(|t| t.min(measurements::MAX_TOL * part.diagonal));
        let own = Options { tol, barriers: barriers.as_ref(), bodies: false, ..*options };
        let done = whole(part, &own, true, watch)?;

        // its regions and groups into the whole's, their facets the mesh's
        let at = |local: &[usize]| -> Vec<usize> { local.iter().filter_map(|&l| facets.get(l).copied()).collect() };
        let (first_region, first_group) = (regions.len(), painted.groups.len());
        for r in watch.watched(done.regions) {
            regions.push(Region { support: at(&r.support), cloud: at(&r.cloud), ..r });
        }
        for (l, &o) in watch.watched(done.painted.owner.iter().enumerate()) {
            if let (Ok(o), Some(owner)) = (usize::try_from(o), facets.get(l).and_then(|&t| painted.owner.get_mut(t))) {
                *owner = (first_group + o) as i64;
            }
        }
        // the area of its groups on surfaces, which its RMS is of
        let mut surfaced = 0.0;
        for g in watch.watched(done.painted.groups) {
            let (id, tris) = (painted.groups.len(), at(&g.tris));
            if g.surface.is_some() {
                surfaced += tris.iter().map(|&t| area(t)).sum::<f64>();
            }
            // a group judged by its mesh's tolerance is judged by its body's
            painted.groups.push(painting::Group { id, tris, tol: g.tol.or(Some(done.mesh.exact())), ..g });
        }
        painted.fills += done.painted.fills;
        // its measurement: every number as the body's own (x its own diagonal, judged by its own tolerance)
        let mut own_area = 0.0;
        for (l, &t) in watch.watched(facets.iter().enumerate()) {
            if let (Some(to), Some(from)) = (deviation.levels.get_mut(t * 3..t * 3 + 3), done.deviation.levels.get(l * 3..l * 3 + 3)) {
                to.copy_from_slice(from);
            }
            if let (Some(to), Some(&from)) = (deviation.triangle.get_mut(t), done.deviation.triangle.get(l)) {
                *to = from;
            }
            own_area += area(t);
        }
        deviation.groups.extend(done.deviation.groups);
        for (s, own) in deviation.share.iter_mut().zip(done.deviation.share) {
            *s += own * own_area;
        }
        deviation.worst_rel = deviation.worst_rel.max(done.deviation.worst_rel);
        if done.deviation.rms_rel.is_finite() {
            sq += done.deviation.rms_rel * done.deviation.rms_rel * surfaced;
            sq_area += surfaced;
        }
        watch.check()?;
        widest = widest.max(done.mesh.exact());
        if let Some(f) = done.settings.face_floor {
            floor = Some(floor.map_or(f, |g| g.max(f)));
        }
        let body = BodyPainted {
            facets,
            diagonal: done.mesh.diagonal,
            tol: done.mesh.exact(),
            on_rel: done.mesh.on_rel,
            mesh: done.mesh,
            settings: done.settings,
            bends: done.bends,
            no_chords: done.no_chords,
            regions: first_region..regions.len(),
            groups: first_group..painted.groups.len(),
            worst_rel: done.deviation.worst_rel,
            rms_rel: done.deviation.rms_rel,
            share: done.deviation.share,
        };
        step.done(|| format!("{} facets, {} groups: {}", body.facets.len(), body.groups.len(), body.tolerances()));
        bodies.push(body);
        let lists: usize = bodies.iter().map(|b| size_of_val(b) + b.facets.len() * size_of::<usize>() + b.mesh.bytes()).sum();
        if kept.set(mesh.bytes() + lists + measured + painting_bytes(&painted, &regions)) {
            watch.check()?;
        }
    }

    // 7. The paintings joined: one of the whole mesh, at the widest of the bodies' tolerances; its measurement the
    // bodies' own put together, each share by its body's area (a facet of no body is on no surface)
    let step = watch.begin("7", "bodies joined");
    painted.unpainted = watch.watched(&painted.owner).filter(|&&o| o < 0).count();
    let total: f64 = watch.watched(&mesh.areas).sum();
    deviation.share[3] += (total - deviation.share.iter().sum::<f64>()).max(0.0);
    if total > 0.0 {
        for s in &mut deviation.share {
            *s /= total;
        }
    }
    deviation.rms_rel = if sq_area > 0.0 { (sq / sq_area).sqrt() } else { f64::NAN };
    mesh.set_tolerance(widest)?;
    let settings = Settings { face_floor: floor.filter(|_| options.settings.face_tol.is_none()), ..options.settings };
    // the whole mesh, the bodies' own and the painting are what is held from here
    drop(kept);
    watch.hold(Holder::Mesh, mesh.bytes() + bodies.iter().map(|b| b.mesh.bytes()).sum::<usize>())?;
    watch.hold(Holder::Regions, 0)?;
    watch.hold(Holder::Painting, painting_bytes(&painted, &[]))?;
    watch.check()?;
    step.done(|| {
        format!(
            "{} groups of {} bodies, {} facets unpainted; deviation (x each body's diagonal) worst {:.1e}, RMS {:.1e}; area on its surface {:.1}%; {}",
            painted.groups.len(),
            bodies.len(),
            painted.unpainted,
            deviation.worst_rel,
            deviation.rms_rel,
            100.0 * deviation.share[0],
            tolerances(&mesh, &settings)
        )
    });
    let no_chords = bodies.iter().all(|b| b.no_chords);
    Ok(Untessellated { mesh, settings, bends: None, no_chords, regions, painted, deviation, bodies })
}

/// The solid of a painting [`untessellate`] made (brep.rs). Of bodies painted apart (`bodies`, not empty), each
/// body's solid is built on its own, of its own mesh at its own tolerance, and the solids put together
/// (brep::build_apart), so a body is built as it was painted: as the part it is. Where a body alone is refused (its
/// facets no solid by its own size's measure), the mesh is built whole, as one painted whole is, and the refusal is
/// given with the solid.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota; Error::Refused for what the
/// builder refuses of the whole mesh.
pub fn solid(mesh: &Mesh, painted: &Painted, bodies: &[BodyPainted], watch: &Watch) -> Result<(Brep, Option<String>), Error> {
    if bodies.is_empty() {
        return super::brep::build_watched(mesh, painted, watch).map(|b| (b, None));
    }
    let apart: Vec<Apart> = bodies.iter().map(|b| Apart { mesh: &b.mesh, facets: &b.facets, groups: b.groups.clone() }).collect();
    match super::brep::build_apart(painted, &apart, watch) {
        Ok(b) => Ok((b, None)),
        Err(Error::Refused(why)) => super::brep::build_watched(mesh, painted, watch).map(|b| (b, Some(why))),
        Err(e) => Err(e),
    }
}

/// Steps 1 to 6 on one mesh ([`untessellate`]). `solid`: the mesh is known to be one (told with its bodies), so
/// step 3 does not check it again.
fn whole(mut mesh: Mesh, options: &Options, solid: bool, watch: &Watch) -> Result<Untessellated, Error> {
    let mut settings = options.settings;
    if let Some(t) = options.tol {
        mesh.set_tolerance(t)?;
    }

    // 1. The tolerances read from the mesh's bends: the point tolerance and the least a facet's midpoints may stray,
    //    each where the caller gave none
    let step = watch.begin("1", "tolerances from the bends");
    let (mut bends, mut no_chords) = (None, false);
    if options.tol.is_none() || settings.face_tol.is_none() {
        let (read, both) = bends::auto_tolerances(&mesh, watch)?;
        bends = Some(read);
        no_chords = both.is_none();
        if let Some((point, floor)) = both {
            if options.tol.is_none() {
                mesh.set_tolerance(point)?;
            }
            if settings.face_tol.is_none() {
                settings.face_floor = Some(floor.max(mesh.exact()));
            }
        }
    }
    step.done(|| match (&bends, no_chords) {
        (None, _) => format!("none read (both given): {}", tolerances(&mesh, &settings)),
        (Some(_), true) => format!("too few chords of curves to read them from: {}", tolerances(&mesh, &settings)),
        (Some(_), false) => tolerances(&mesh, &settings),
    });

    // 2. The tolerance game: both tolerances widened while that lets trial regions hold more (none when the point
    //    tolerance was given)
    let step = watch.begin("2", "tolerance game");
    let widened =
        if options.tol.is_none() && options.flow == Flow::Classic { Some(painting::calibrate(&mut mesh, true, &mut settings, watch)?) } else { None };
    step.done(|| match widened {
        None if options.flow == Flow::Ng => format!("not played (the NG flow): {}", tolerances(&mesh, &settings)),
        None => format!("not played (the point tolerance given): {}", tolerances(&mesh, &settings)),
        Some(n) => format!("widened {n} times: {}", tolerances(&mesh, &settings)),
    });

    // 3. A solid asked for: the mesh checked as one before it is painted (an open or non-manifold mesh refused)
    let step = watch.begin("3", "solid check");
    if options.solid && !solid {
        match super::brep::check_watched(&mesh, watch) {
            Err(Error::Refused(why)) => return Err(Error::Refused(format!("no solid: {why}"))),
            r => {
                r?;
            }
        }
    }
    step.done(|| match (options.solid, solid) {
        (true, true) => "the mesh is a solid (told with its bodies)".to_string(),
        (true, false) => "the mesh is a solid".to_string(),
        (false, _) => "no solid asked for".to_string(),
    });

    // 4. The regions: each a surface and the facets it holds (the painter's stages, 4.1 .., in painting.rs)
    let step = watch.begin("4", "regions");
    let regions = match options.flow {
        Flow::Classic => painting::surfaces_set(&mesh, watch, &settings)?,
        Flow::Ng => painting::surfaces_ng(
            &mesh,
            settings.face_tol(),
            painting::ExplorerNg { overlap: settings.overlap, weak_fences: settings.weak_fences, barriers: options.barriers },
            watch,
        )?,
    };
    step.done(|| format!("{} regions", regions.len()));

    // 5. The painting: each facet given to one group, the regions' surfaces as they hold them
    let step = watch.begin("5", "painting");
    let painted = painting::painted(&mesh, &regions, watch)?;
    step.done(|| {
        let c = type_counts(&painted.groups);
        format!(
            "{} groups: {} planes, {} cylinders, {} cones, {} spheres, {} tori, {} with no surface; {} facets unpainted",
            painted.groups.len(),
            c[0],
            c[1],
            c[2],
            c[3],
            c[4],
            c[5],
            painted.unpainted
        )
    });

    // 6. The measurement: each group's deviation from its surface, the share of the area on it
    let step = watch.begin("6", "measurement");
    let deviation = measurements::measure(&mesh, &painted, watch);
    watch.check()?;
    step.done(|| {
        format!(
            "deviation (x the diagonal) worst {:.1e}, RMS {:.1e}; area on its surface {:.1}%",
            deviation.worst_rel,
            deviation.rms_rel,
            100.0 * deviation.share[0]
        )
    });

    Ok(Untessellated { mesh, settings, bends, no_chords, regions, painted, deviation, bodies: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A unit cube's 12 facets.
    fn cube() -> Mesh {
        let p = |i: usize| [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut v = Vec::new();
        for q in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for c in t {
                    v.extend_from_slice(&p(c));
                }
            }
        }
        Mesh::new(v).unwrap()
    }

    /// A cube's 12 facets, of side `s` at `o`, facing out, or into it (`inward`: a cavity's shell).
    fn cube_at(o: [f64; 3], s: f64, inward: bool) -> Vec<f64> {
        let mut v: Vec<f64> = cube().positions.chunks(3).flat_map(|c| [o[0] + s * c[0], o[1] + s * c[1], o[2] + s * c[2]]).collect();
        if inward {
            for t in v.chunks_mut(9) {
                for k in 0..3 {
                    t.swap(3 + k, 6 + k);
                }
            }
        }
        v
    }

    /// A cube of side 100 and one of side 1 beside it, painted body by body: each at a tolerance of its own size,
    /// the same fraction of its own diagonal; one painting of the whole mesh, the groups numbered body after body,
    /// each group's and region's facets its body's; the steps 0, each body's 1 to 6 inside its own, then 7; and the
    /// solid built of the painting has the two bodies.
    #[test]
    fn a_solid_of_several_bodies_is_painted_body_by_body() {
        let mut p = cube_at([0.0; 3], 100.0, false);
        p.extend(cube_at([200.0, 0.0, 0.0], 1.0, false));
        for flow in [Flow::Classic, Flow::Ng] {
            let told = Mutex::new(Vec::new());
            let progress = |p: super::super::watch::Progress<'_>| match p {
                super::super::watch::Progress::Begun { number, .. } => told.lock().unwrap().push(format!("+{number}")),
                super::super::watch::Progress::Step(s) => told.lock().unwrap().push(format!("-{}", s.number)),
                _ => {}
            };
            let never = || false;
            let watch = Watch::new(&never, &progress);
            let done = untessellate(Mesh::new(p.clone()).unwrap(), &Options { bodies: true, flow, ..Options::default() }, &watch).unwrap();
            let [big, small] = &done.bodies[..] else { panic!("{flow:?}: {} bodies", done.bodies.len()) };
            assert_eq!((big.facets.clone(), small.facets.clone()), ((0..12).collect::<Vec<_>>(), (12..24).collect::<Vec<_>>()), "{flow:?}");
            assert!((big.diagonal / small.diagonal - 100.0).abs() < 1e-9 && big.on_rel == small.on_rel, "{flow:?}");
            assert!((big.tol / small.tol - 100.0).abs() < 1e-9, "{flow:?}: {} and {}", big.tol, small.tol);
            // the whole mesh is at the widest of them, or its own least
            assert!(done.mesh.exact() >= big.tol && done.mesh.exact() <= 2.0 * big.tol, "{flow:?}: {}", done.mesh.exact());
            assert_eq!((done.painted.groups.len(), done.painted.unpainted, done.painted.fills), (12, 0, 12), "{flow:?}");
            assert_eq!((big.groups.clone(), small.groups.clone()), (0..6, 6..12), "{flow:?}");
            assert_eq!((big.regions.clone(), small.regions.clone()), (0..6, 6..12), "{flow:?}");
            for b in &done.bodies {
                for (i, g) in done.painted.groups.iter().enumerate().filter(|(i, _)| b.groups.contains(i)) {
                    assert!(g.id == i && g.tris.len() == 2 && g.tris.iter().all(|t| b.facets.contains(t)), "{flow:?}: group {i}");
                    assert!(g.tris.iter().all(|&t| done.painted.owner[t] == i as i64), "{flow:?}: group {i}");
                    // judged by its own body's tolerance, not the whole mesh's
                    assert!(g.tol.is_some_and(|t| t <= 2.5 * b.tol + 1e-12), "{flow:?}: group {i} at {:?} of {}", g.tol, b.tol);
                }
                for r in &done.regions[b.regions.clone()] {
                    assert!(r.support.iter().chain(&r.cloud).all(|t| b.facets.contains(t)), "{flow:?}");
                }
            }
            assert_eq!(type_counts(&done.painted.groups), [12, 0, 0, 0, 0, 0], "{flow:?}");
            // measured as the bodies' own put together: each number x its own body's diagonal
            assert!(done.deviation.share[0] > 0.999 && done.deviation.groups.len() == 12, "{flow:?}");
            assert_eq!((done.deviation.levels.len(), done.deviation.triangle.len()), (72, 24), "{flow:?}");
            assert!(done.deviation.triangle.iter().all(|d| *d <= big.on_rel), "{flow:?}");
            assert_eq!(done.deviation.worst_rel, big.worst_rel.max(small.worst_rel), "{flow:?}");
            for (g, d) in done.painted.groups.iter().zip(&done.deviation.groups) {
                let own = if big.groups.contains(&g.id) { big } else { small };
                assert!((d.max_rel * own.diagonal - d.max).abs() <= 1e-12 * own.diagonal, "{flow:?}: group {}", g.id);
                assert_eq!(d.verdict, measurements::Verdict::On, "{flow:?}: group {}", g.id);
            }
            let told = told.into_inner().unwrap();
            let top: Vec<&str> = told.iter().map(String::as_str).filter(|n| !n[1..].contains('.') || n[1..].starts_with("0.")).collect();
            let body = ["+1", "-1", "+2", "-2", "+3", "-3", "+4", "-4", "+5", "-5", "+6", "-6"];
            let want: Vec<&str> =
                ["+0", "-0", "+0.1"].into_iter().chain(body).chain(["-0.1", "+0.2"]).chain(body).chain(["-0.2", "+7", "-7"]).collect();
            assert_eq!(top, want, "{flow:?}");
            // the solid: each body built on its own, at its own tolerance, the two put together
            let (solid, whole) = super::solid(&done.mesh, &done.painted, &done.bodies, &Watch::none()).unwrap();
            assert_eq!((solid.bodies, solid.surface_faces(), solid.facet_faces(), whole), (2, 12, 0, None), "{flow:?}");
            assert_eq!((solid.vertices.len(), solid.edges.len(), solid.shells.len()), (16, 24, 2), "{flow:?}");
            assert_eq!(solid.tolerance, big.tol.max(1e-9 * big.diagonal), "{flow:?}");
            assert!((solid.mesh_volume - 1_000_001.0).abs() < 1e-6, "{flow:?}: {}", solid.mesh_volume);
            for (f, face) in solid.faces.iter().enumerate() {
                let body = usize::from(f >= 6);
                assert_eq!((face.body, face.shell), (body, body), "{flow:?}: face {f}");
                let ends = face.loops.iter().flatten().flat_map(|&(e, _)| [solid.edges[e].start, solid.edges[e].end]);
                assert!(ends.clone().count() == 8 && ends.into_iter().all(|v| (v >= 8) == (body == 1)), "{flow:?}: face {f}");
            }
            // each facet's face is its own body's, and holds it
            for (t, &f) in solid.facet_face.iter().enumerate() {
                assert_eq!(solid.faces[f].body, usize::from(t >= 12), "{flow:?}: facet {t}");
            }
            let one = super::super::brep::build(&done.mesh, &done.painted).unwrap();
            assert_eq!((one.bodies, one.faces.len(), one.edges.len(), one.vertices.len()), (2, 12, 24, 16), "{flow:?}");
        }
    }

    /// What is not a solid of several bodies is painted whole, asked or not: a cube, a cube with a cavity (two
    /// pieces, one body), and two cubes one of which has a facet missing (no solid).
    #[test]
    fn one_body_or_no_solid_is_painted_whole_whatever_is_asked() {
        let mut hollow = cube_at([0.0; 3], 3.0, false);
        hollow.extend(cube_at([1.0; 3], 1.0, true));
        let mut open = cube_at([0.0; 3], 1.0, false);
        open.truncate(9 * 11);
        open.extend(cube_at([5.0, 0.0, 0.0], 1.0, false));
        for (name, p) in [("a cube", cube_at([0.0; 3], 1.0, false)), ("a cavity", hollow), ("an open cube and a whole one", open)] {
            let paint =
                |bodies: bool| untessellate(Mesh::new(p.clone()).unwrap(), &Options { bodies, ..Options::default() }, &Watch::none()).unwrap();
            let (asked, plain) = (paint(true), paint(false));
            assert!(asked.bodies.is_empty() && plain.bodies.is_empty(), "{name}");
            assert_eq!(asked.painted.owner, plain.painted.owner, "{name}");
            assert_eq!(asked.mesh.exact(), plain.mesh.exact(), "{name}");
            let tris = |u: &Untessellated| u.painted.groups.iter().map(|g| g.tris.clone()).collect::<Vec<_>>();
            assert_eq!(tris(&asked), tris(&plain), "{name}");
        }
        // a solid asked for too: the cavity's mesh is one (told with its bodies, not checked again), the open one none
        let solid = Options { bodies: true, solid: true, ..Options::default() };
        let mut hollow = cube_at([0.0; 3], 3.0, false);
        hollow.extend(cube_at([1.0; 3], 1.0, true));
        assert!(untessellate(Mesh::new(hollow).unwrap(), &solid, &Watch::none()).is_ok());
        let mut open = cube_at([0.0; 3], 1.0, false);
        open.truncate(9 * 11);
        open.extend(cube_at([5.0, 0.0, 0.0], 1.0, false));
        let refused = untessellate(Mesh::new(open).unwrap(), &solid, &Watch::none()).err();
        assert!(matches!(&refused, Some(Error::Refused(why)) if why.starts_with("no solid: ")), "{refused:?}");
    }

    /// A small body whose facets alone are no solid by its own size's measure (a corner of one facet off the others'
    /// by less than the whole mesh pairs vertices within, more than the body's own mesh does): the solid is built of
    /// the whole mesh, as a mesh painted whole is, and the body's refusal is given with it.
    #[test]
    fn a_body_refused_alone_is_built_with_the_whole_mesh() {
        let big = cube_at([0.0; 3], 1000.0, false);
        // the whole mesh pairs vertices within about 2.4e-3, the small cube's own within 1.7e-6
        let cracked = [5e-4, -5e-4].into_iter().find_map(|d| {
            let mut p = big.clone();
            let mut small = cube_at([2000.0, 0.0, 0.0], 1.0, false);
            small[0] += d;
            p.extend(small);
            let told = super::super::brep::bodies(&Mesh::new(p.clone()).unwrap());
            (told.refused.is_none() && told.count == 2).then_some(p)
        });
        let p = cracked.expect("the corner moved either way is paired with the others in the whole mesh");
        let done = untessellate(Mesh::new(p).unwrap(), &Options { bodies: true, ..Options::default() }, &Watch::none()).unwrap();
        assert_eq!(done.bodies.len(), 2);
        let (solid, whole) = super::solid(&done.mesh, &done.painted, &done.bodies, &Watch::none()).unwrap();
        assert!(whole.as_deref().is_some_and(|why| why.starts_with("body 2: ")), "{whole:?}");
        // the whole mesh's solid, at the whole mesh's tolerance (the facet apart in its body's mesh may be a face more)
        assert_eq!((solid.bodies, solid.tolerance), (2, done.mesh.exact().max(1e-9 * done.mesh.diagonal)));
        assert!(solid.faces.len() >= 12 && solid.facet_face.len() == 24, "{} faces", solid.faces.len());
    }

    /// A tolerance given holds for every body; a body too small to take it is painted at the most it can.
    #[test]
    fn a_tolerance_given_is_each_bodys_up_to_what_it_can_take() {
        let mut p = cube_at([0.0; 3], 100.0, false);
        p.extend(cube_at([200.0, 0.0, 0.0], 1.0, false));
        let options = Options { bodies: true, tol: Some(0.5), ..Options::default() };
        let done = untessellate(Mesh::new(p).unwrap(), &options, &Watch::none()).unwrap();
        let [big, small] = &done.bodies[..] else { panic!("{} bodies", done.bodies.len()) };
        assert!((big.tol - 0.5).abs() < 1e-12, "{}", big.tol);
        assert!((small.tol - measurements::MAX_TOL * small.diagonal).abs() < 1e-12 && small.tol < 0.5, "{}", small.tol);
        assert!((done.mesh.exact() - 0.5).abs() < 1e-12, "{}", done.mesh.exact());
    }

    /// Stopped at any ask, painting body by body is cancelled.
    #[test]
    fn painting_body_by_body_stops_when_told() {
        let mut p = cube_at([0.0; 3], 100.0, false);
        p.extend(cube_at([200.0, 0.0, 0.0], 1.0, false));
        for flow in [Flow::Classic, Flow::Ng] {
            let options = Options { bodies: true, flow, ..Options::default() };
            let asks = AtomicUsize::new(0);
            let count = || {
                asks.fetch_add(1, Ordering::Relaxed);
                false
            };
            untessellate(Mesh::new(p.clone()).unwrap(), &options, &Watch::new(&count, &|_| {})).unwrap();
            let n = asks.load(Ordering::Relaxed);
            assert!(n > 12, "{flow:?}: {n} asks");
            for k in 0..n {
                let seen = AtomicUsize::new(0);
                let stop = || seen.fetch_add(1, Ordering::Relaxed) >= k;
                let stopped = untessellate(Mesh::new(p.clone()).unwrap(), &options, &Watch::new(&stop, &|_| {}));
                assert!(matches!(stopped, Err(Error::Cancelled)), "{flow:?}: stopped at ask {k} of {n}: {:?}", stopped.err());
            }
        }
    }

    #[test]
    fn every_step_is_told_in_order_and_timed_by_the_callers_clock() {
        let steps = Mutex::new(Vec::new());
        let progress = |p: super::super::watch::Progress<'_>| {
            if let super::super::watch::Progress::Step(s) = p {
                steps.lock().unwrap().push((s.number.to_string(), s.seconds));
            }
        };
        // a clock that ticks one second each time it is read
        let ticks = AtomicUsize::new(0);
        let clock = || ticks.fetch_add(1, Ordering::Relaxed) as f64;
        let never = || false;
        let watch = Watch::new(&never, &progress).with_clock(&clock);
        let done = untessellate(cube(), &Options::default(), &watch).unwrap();
        assert_eq!(done.painted.groups.len(), 6);
        let steps = steps.into_inner().unwrap();
        let top: Vec<&str> = steps.iter().map(|(n, _)| n.as_str()).filter(|n| !n.contains('.')).collect();
        assert_eq!(top, ["1", "2", "3", "4", "5", "6"]);
        // the painter's stages inside step 4, numbered on
        assert!(steps.iter().any(|(n, _)| n.starts_with("4.")));
        assert!(steps.iter().all(|(_, s)| s.is_some_and(|s| s >= 1.0)));
    }

    #[test]
    fn the_ng_flow_paints_by_the_same_steps_with_no_game_and_no_planes_first() {
        let said = Mutex::new(Vec::new());
        let progress = |p: super::super::watch::Progress<'_>| {
            if let super::super::watch::Progress::Step(s) = p {
                said.lock().unwrap().push((s.number.to_string(), s.said.to_string()));
            }
        };
        let never = || false;
        let watch = Watch::new(&never, &progress);
        let done = untessellate(cube(), &Options { flow: Flow::Ng, ..Options::default() }, &watch).unwrap();
        assert_eq!(type_counts(&done.painted.groups), [6, 0, 0, 0, 0, 0]);
        assert_eq!(done.painted.unpainted, 0);
        let said = said.into_inner().unwrap();
        let top: Vec<&str> = said.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(top, ["1", "2", "3", "4.1", "4.2", "4.3", "4.4", "4", "5", "6"]);
        assert!(said[1].1.starts_with("not played (the NG flow)"), "{}", said[1].1);
    }

    #[test]
    fn each_step_is_told_as_it_begins_then_as_it_ends() {
        use super::super::watch::Progress;
        let told = Mutex::new(Vec::new());
        let progress = |p: Progress<'_>| match p {
            Progress::Begun { number, .. } => told.lock().unwrap().push(format!("+{number}")),
            Progress::Step(s) => told.lock().unwrap().push(format!("-{}", s.number)),
            _ => {}
        };
        let never = || false;
        let watch = Watch::new(&never, &progress);
        untessellate(cube(), &Options::default(), &watch).unwrap();
        let told = told.into_inner().unwrap();
        // each step begins once, before it ends, and ends once; the flow's first step begins first and its last ends last
        for (i, t) in told.iter().enumerate().filter(|(_, t)| t.starts_with('-')) {
            let begun = format!("+{}", &t[1..]);
            assert_eq!(told[..i].iter().filter(|b| **b == begun).count(), 1, "{t} begun once before it ends");
            assert_eq!(told.iter().filter(|e| *e == t).count(), 1, "{t} ends once");
        }
        assert_eq!(told.iter().filter(|t| t.starts_with('+')).count(), told.iter().filter(|t| t.starts_with('-')).count());
        assert_eq!((told.first().map(String::as_str), told.last().map(String::as_str)), (Some("+1"), Some("-6")));
    }

    #[test]
    fn without_a_clock_no_step_is_timed() {
        let seconds = Mutex::new(Vec::new());
        let progress = |p: super::super::watch::Progress<'_>| {
            if let super::super::watch::Progress::Step(s) = p {
                seconds.lock().unwrap().push(s.seconds);
            }
        };
        let never = || false;
        let watch = Watch::new(&never, &progress);
        untessellate(cube(), &Options::default(), &watch).unwrap();
        let seconds = seconds.into_inner().unwrap();
        assert!(!seconds.is_empty() && seconds.iter().all(Option::is_none));
    }
}
