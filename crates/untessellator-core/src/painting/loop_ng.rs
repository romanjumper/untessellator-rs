//! THE NG LOOP: the regions of the NG flow (pipeline::Flow::Ng; rfc/0001-explorer-ng.md). The facets are grouped
//! by likeness first (likeness_ng.rs), and taken from the best group down, each group's in the classic flow's seeding order, the
//! most curved first; each no region has yet is explored from by the NG walk ([`ExplorerNg`]),
//! and what the walk wins is a region as it stands: no planes found first, no passes, nothing merged, claimed or fitted
//! again after. The regions may overlap if asked ([`ExplorerNg::overlap`]): a walk is still seeded only where nothing is painted,
//! but takes what its surface holds, painted or not. A region whose surface was possible at most when it won is weak
//! (painting::Region::weak): no seed is taken on its facets; by default its facets stop the walks after it as any other
//! region's, else they may spread into them ([`ExplorerNg::weak_fences`]). No walk steps across an edge the caller shut
//! ([`ExplorerNg::barriers`], barrier_ng.rs). Last, a region another holds every facet of is dropped (cover_ng.rs). The painting gives a facet of several to one of them (painting::painted).

use super::cover_ng::uncovered;
use super::likeness_ng::best_first;
use super::*;

/// The regions of `mesh` as `explorer` walks them, the largest first, every facet but the degenerate ones in one (at least,
/// where they may overlap). Each one's tolerance is a little past its farthest corner (WIDEN_MARGIN), at least the mesh's and at most SHORT_REACH x it.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn surfaces_ng(mesh: &Mesh, face_tol: FaceTol, explorer: ExplorerNg, watch: &Watch) -> Result<Vec<Region>, Error> {
    // the barriers the walks are given are counted with the mesh they are of
    watch.hold(Holder::Mesh, mesh.bytes() + explorer.barriers.map_or(0, Barriers::bytes))?;
    let step = watch.begin("4.1", "the facets grouped by likeness");
    let like = likeness(mesh, watch)?;
    step.done(|| match like.groups.first() {
        Some(g) => format!(
            "{} groups; the best: {} facets, {:.2} alike, its outline's roughness {:.1} degrees a corner",
            like.groups.len(),
            g.facets,
            g.alike,
            g.rough
        ),
        None => "no facets".to_string(),
    });

    let step = watch.begin("4.2", "the seeds, the best group first, in each the most curved facet");
    let order = best_first(&seeds_curved_first(mesh, watch)?, &like, watch)?;
    drop(like);
    step.done(|| format!("{} facets", order.len()));

    let step = watch.begin("4.3", "the loop: a walk from each facet no region has");
    let mut charge = watch.charge("the NG loop: each facet's region");
    charge.set(2 * mesh.count * std::mem::size_of::<usize>());
    watch.check()?;
    // the region each facet is painted by first, which no seed is taken on; and the one a walk stops at: none where only weak
    // regions hold it, unless they fence
    let mut owner = vec![usize::MAX; mesh.count];
    let mut walls = vec![usize::MAX; mesh.count];
    let mut regions: Vec<Region> = Vec::new();
    // the facets painted, and the regions' facets in all: more, where they overlap
    let (mut done, mut held) = (0, 0);
    watch.record_coarse(|| Event::FillBegun);
    for &seed in watch.watched(&order) {
        if owner.get(seed) != Some(&usize::MAX) {
            continue;
        }
        watch.progress(Stage::Painting, done, order.len());
        let Explored { surface, facets, weak, .. } = explorer.explore(seed, mesh, &walls, face_tol, mesh.exact(), watch);
        // a walk stopped: its result is none
        watch.check()?;
        let region = regions.len();
        let mut support: Vec<usize> = watch.watched(facets).filter(|&t| walls.get(t).is_some_and(|&o| explorer.overlap || o == usize::MAX)).collect();
        // a walk holds its seed; were one not to, the seed on its own plane, so the loop ends
        let (surface, weak) = if support.contains(&seed) {
            (surface, weak)
        } else {
            support = vec![seed];
            (Surface::Plane { origin: mesh.centroids[seed], normal: mesh.normals[seed] }, false)
        };
        support.sort_unstable();
        for &t in watch.watched(&support) {
            if owner[t] == usize::MAX {
                owner[t] = region;
                done += 1;
            }
            // a weak region's facets stay open to the walks after, unless weak regions fence; any other's close
            if (!weak || explorer.weak_fences) && walls[t] == usize::MAX {
                walls[t] = region;
            }
        }
        held += support.len();
        let far = worst_distance(&support, mesh, &surface, f64::INFINITY, watch);
        // as the classic flow's regions: the measurement counts a facet farther off than this as off its surface, however
        // wide the walk's own limit was
        let tol = (WIDEN_MARGIN * far).clamp(mesh.exact(), SHORT_REACH * mesh.exact());
        let v = Region { surface, support, tol, kept: false, cloud: Vec::new(), weak };
        watch.record_coarse(|| Event::RegionAdded { region, kind: v.surface.kind(), facets: v.support.clone() });
        surfaced(watch, Some(region), &v, mesh);
        regions.push(v);
        // the ledger: the facets' regions and the regions' facets
        charge.set((mesh.count + held) * std::mem::size_of::<usize>() + regions.len() * std::mem::size_of::<Region>());
        watch.check()?;
    }
    watch.check()?;
    watch.progress(Stage::Painting, order.len(), order.len());
    step.done(|| match explorer.barriers {
        Some(b) => format!("{} regions; {} barrier edge{} shut to the walks", regions.len(), b.edges(), if b.edges() == 1 { "" } else { "s" }),
        None => format!("{} regions", regions.len()),
    });
    drop(charge);

    let step = watch.begin("4.4", "the cleanup: a region another holds every facet of dropped");
    let found = regions.len();
    let mut regions = uncovered(regions, mesh.count, watch)?;
    step.done(|| format!("{} of {found} regions dropped, {} left", found - regions.len(), regions.len()));
    regions.sort_by(by_size);
    Ok(regions)
}
