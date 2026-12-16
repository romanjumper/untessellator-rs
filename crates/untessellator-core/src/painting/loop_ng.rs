//! THE NG LOOP: the regions of the NG flow (pipeline::Flow::Ng; rfc/0001-explorer-ng.md). The facets in the classic
//! flow's seeding order, the most curved first; each no region has yet is explored from by the NG walk ([`ExplorerNg`]),
//! and what the walk wins is a region as it stands: no planes found first, no passes, nothing merged, claimed or fitted
//! again after. So what a walk reads is what is painted.

use super::*;

/// The regions of `mesh`, the largest first, every facet but the degenerate ones in one. Each one's tolerance is a
/// little past its farthest corner (WIDEN_MARGIN), at least the mesh's and at most SHORT_REACH x it.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn surfaces_ng(mesh: &Mesh, face_tol: FaceTol, watch: &Watch) -> Result<Vec<Region>, Error> {
    watch.hold(Holder::Mesh, mesh.bytes())?;
    let step = watch.begin("4.1", "the seeds, the most curved facet first");
    let order = seeds_curved_first(mesh, watch)?;
    step.done(|| format!("{} facets", order.len()));

    let step = watch.begin("4.2", "the loop: a walk from each facet no region has");
    let mut charge = watch.charge("the NG loop: each facet's region");
    charge.set(mesh.count * std::mem::size_of::<usize>());
    watch.check()?;
    let mut owner = vec![usize::MAX; mesh.count];
    let mut regions: Vec<Region> = Vec::new();
    let mut held = 0;
    watch.record_coarse(|| Event::FillBegun);
    for &seed in watch.watched(&order) {
        if owner.get(seed) != Some(&usize::MAX) {
            continue;
        }
        watch.progress(Stage::Painting, held, order.len());
        let Explored { surface, facets, .. } = ExplorerNg.explore(seed, mesh, &owner, face_tol, mesh.exact(), watch);
        // a walk stopped: its result is none
        watch.check()?;
        let region = regions.len();
        let mut support: Vec<usize> = watch.watched(facets).filter(|&t| owner.get(t) == Some(&usize::MAX)).collect();
        // a walk holds its seed; were one not to, the seed on its own plane, so the loop ends
        let surface = if support.contains(&seed) {
            surface
        } else {
            support = vec![seed];
            Surface::Plane { origin: mesh.centroids[seed], normal: mesh.normals[seed] }
        };
        support.sort_unstable();
        for &t in watch.watched(&support) {
            owner[t] = region;
        }
        held += support.len();
        let far = worst_distance(&support, mesh, &surface, f64::INFINITY, watch);
        // as the classic flow's regions: the measurement counts a facet farther off than this as off its surface, however
        // wide the walk's own limit was
        let tol = (WIDEN_MARGIN * far).clamp(mesh.exact(), SHORT_REACH * mesh.exact());
        let v = Region { surface, support, tol, kept: false, cloud: Vec::new() };
        watch.record_coarse(|| Event::RegionAdded { region, kind: v.surface.kind(), facets: v.support.clone() });
        surfaced(watch, Some(region), &v, mesh);
        regions.push(v);
        // the ledger: the facets' regions and the regions' facets
        charge.set((mesh.count + held) * std::mem::size_of::<usize>() + regions.len() * std::mem::size_of::<Region>());
        watch.check()?;
    }
    watch.check()?;
    watch.progress(Stage::Painting, order.len(), order.len());
    step.done(|| format!("{} regions", regions.len()));
    regions.sort_by(by_size);
    Ok(regions)
}
