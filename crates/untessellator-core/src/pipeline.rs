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
//! The NG flow ([`Flow::Ng`]) keeps the steps and their numbers but plays no tolerance game (2) and reads its regions (4)
//! by the NG loop alone (painting::surfaces_ng), seeded from the facets grouped by likeness: no planes found first, no passes.
//!
//! [`Progress::Step`]: super::watch::Progress::Step

use super::bends::{self, Bends};
use super::measurements::{self, Deviation};
use super::mesh::Mesh;
use super::painting::{self, Region, Settings};
use super::painting::{Painted, type_counts};
use super::watch::{Error, Watch};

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
    pub deviation: Deviation,
}

/// The tolerances as a reader says them.
pub fn tolerances(mesh: &Mesh, settings: &Settings) -> String {
    let face = match (settings.face_tol, settings.face_floor) {
        (Some(f), _) => format!("{f:.3e}"),
        (None, Some(f)) => format!("each chord's own sag, at least {f:.3e}"),
        (None, None) => "each chord's own sag".to_string(),
    };
    format!("point {:.3e} ({:.1e} x the diagonal), face {face}", mesh.exact(), mesh.on_rel)
}

/// THE FLOW (see the module): `mesh` painted as `options` asks, every step told to `watch`, every surface fitted
/// recorded in `trace`.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota; Error::Refused for a tolerance
/// the mesh cannot take, or ("no solid: ..") a solid asked of a mesh that is none.
pub fn untessellate(mut mesh: Mesh, options: &Options, watch: &Watch) -> Result<Untessellated, Error> {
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
    if options.solid {
        match super::brep::check_watched(&mesh, watch) {
            Err(Error::Refused(why)) => return Err(Error::Refused(format!("no solid: {why}"))),
            r => {
                r?;
            }
        }
    }
    step.done(|| if options.solid { "the mesh is a solid".to_string() } else { "no solid asked for".to_string() });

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

    Ok(Untessellated { mesh, settings, bends, no_chords, regions, painted, deviation })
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
