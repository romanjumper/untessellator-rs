//! A region whose border touches itself made one a patch can take. A patch's facets are one face with a simple border:
//! round each of its vertices they follow each other edge to edge in one run. Where a region painted facet by facet
//! narrows to a point (two parts of it meeting at a vertex only, or a hole reaching the border there), the facets round
//! that vertex fall into several runs, and the border passes through it more than once. Letting go all but the largest
//! run there, and then all but the largest piece, leaves a face of the same extent but for those few facets.

use super::super::hashing::HashMap;
use super::super::mesh::{Mesh, welded_held};
use super::super::watch::{Error, Watch, map_bytes, vec_bytes};

/// The most rounds of letting go: a run let go may leave the border touching itself at a vertex beside it, so the
/// facets are looked at again; a region that still has such a vertex after these is given back as it then is.
const ROUNDS: usize = 64;

/// No facet.
const NONE: u32 = u32::MAX;

/// A corner's set among `parent` (corners joined across the edges at their vertex), the path to it halved.
fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while let Some(&p) = parent.get(i as usize) {
        if p == i {
            break;
        }
        let above = parent.get(p as usize).copied().unwrap_or(p);
        if let Some(x) = parent.get_mut(i as usize) {
            *x = above;
        }
        i = above;
    }
    i
}

/// The facets `facets` of `mesh` (each once, ascending) without those that make their border touch itself (see the
/// module): at a vertex whose facets are in more than one run, the largest run is kept (the first of equal ones); of
/// the pieces then left, the largest. Facets of no area are kept as they are (a fit leaves them out). An edge of more
/// than two of the facets joins no runs, so of the runs it parts the largest is kept too; what is left is for a fit to
/// take or refuse. A region with no such vertex and in one piece comes back whole.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn unpinched(mesh: &Mesh, facets: &[usize], watch: &Watch) -> Result<Vec<usize>, Error> {
    let (idx, _verts, _welded) = welded_held(mesh, watch);
    watch.check()?;
    let corners = |t: usize| -> Option<[u32; 3]> {
        let c = idx.get(t * 3..t * 3 + 3)?;
        (c[0] != c[1] && c[1] != c[2] && c[0] != c[2]).then(|| [c[0], c[1], c[2]])
    };
    let mut list: Vec<usize> = watch.watched(facets).copied().filter(|&t| t < mesh.count).collect();
    list.sort_unstable();
    list.dedup();
    // the facets of no area: outside the question
    let flat: Vec<usize> = watch.watched(&list).copied().filter(|&t| corners(t).is_none()).collect();
    list.retain(|&t| corners(t).is_some());
    watch.check()?;
    let key = |a: u32, b: u32| if a < b { (a, b) } else { (b, a) };
    let mut held = watch.charge("a patch's facets unpinched");
    for round in 0..=ROUNDS {
        let n = list.len();
        if n == 0 {
            break;
        }
        // each edge's first facet and how many facets it has; the corners at a vertex joined across an edge of two
        let mut first: HashMap<(u32, u32), (u32, u32)> = HashMap::default();
        let mut parent: Vec<u32> = watch.indices(3 * n).map(|i| i as u32).collect();
        // the facets joined across the edges of two, for the pieces
        let mut piece: Vec<u32> = watch.indices(n).map(|i| i as u32).collect();
        if held.set(vec_bytes(&list) + vec_bytes(&flat) + vec_bytes(&parent) + vec_bytes(&piece)) {
            break;
        }
        for (i, &t) in watch.watched(list.iter().enumerate()) {
            if held.at(i, || vec_bytes(&list) + vec_bytes(&flat) + vec_bytes(&parent) + vec_bytes(&piece) + map_bytes(&first)) {
                break;
            }
            let Some(c) = corners(t) else { continue };
            for k in 0..3 {
                let e = first.entry(key(c[k], c[(k + 1) % 3])).or_insert((NONE, 0));
                e.1 = e.1.saturating_add(1);
                if e.0 == NONE {
                    e.0 = i as u32;
                }
            }
        }
        watch.check()?;
        for (i, &t) in watch.watched(list.iter().enumerate()) {
            let Some(c) = corners(t) else { continue };
            for k in 0..3 {
                let (a, b) = (c[k], c[(k + 1) % 3]);
                let Some(&(j, count)) = first.get(&key(a, b)) else { continue };
                if count != 2 || j as usize == i {
                    continue;
                }
                let Some(other) = list.get(j as usize).and_then(|&u| corners(u)) else { continue };
                // the two facets' corners at each end of the edge are of one run round that vertex
                for (mine, v) in [(k, a), ((k + 1) % 3, b)] {
                    let Some(theirs) = other.iter().position(|&x| x == v) else { continue };
                    let (x, y) = (root(&mut parent, (3 * i + mine) as u32), root(&mut parent, 3 * j + theirs as u32));
                    if x != y
                        && let Some(p) = parent.get_mut(x.max(y) as usize)
                    {
                        *p = x.min(y);
                    }
                }
                let (x, y) = (root(&mut piece, i as u32), root(&mut piece, j));
                if x != y
                    && let Some(p) = piece.get_mut(x.max(y) as usize)
                {
                    *p = x.min(y);
                }
            }
        }
        watch.check()?;
        // each vertex's runs: (vertex, run), sorted, so a vertex's runs lie together and each run's corners too
        let mut runs: Vec<(u32, u32)> = Vec::with_capacity(3 * n);
        for (i, &t) in watch.watched(list.iter().enumerate()) {
            let Some(c) = corners(t) else { continue };
            for (k, &v) in c.iter().enumerate() {
                runs.push((v, root(&mut parent, (3 * i + k) as u32)));
            }
        }
        if held.set(vec_bytes(&list) + vec_bytes(&flat) + vec_bytes(&parent) + vec_bytes(&piece) + map_bytes(&first) + vec_bytes(&runs)) {
            break;
        }
        runs.sort_unstable();
        watch.check()?;
        // the runs let go: at a vertex of several, all but the largest
        let mut gone = vec![false; 3 * n];
        if held.set(
            vec_bytes(&list) + vec_bytes(&flat) + vec_bytes(&parent) + vec_bytes(&piece) + map_bytes(&first) + vec_bytes(&runs) + vec_bytes(&gone),
        ) {
            break;
        }
        let mut any = false;
        let mut at = 0usize;
        while at < runs.len() {
            if watch.ticks(1) {
                break;
            }
            let v = runs[at].0;
            let end = at + runs[at..].partition_point(|e| e.0 == v);
            let mut best = (0usize, NONE);
            let mut k = at;
            let mut several = false;
            while k < end {
                let run = runs[k].1;
                let size = runs[k..end].partition_point(|e| e.1 == run);
                several |= k > at;
                if size > best.0 {
                    best = (size, run);
                }
                k += size.max(1);
            }
            if several {
                for e in &runs[at..end] {
                    if e.1 != best.1
                        && let Some(g) = gone.get_mut(e.1 as usize)
                    {
                        *g = true;
                        any = true;
                    }
                }
            }
            at = end;
        }
        watch.check()?;
        if any && round < ROUNDS {
            let mut kept = Vec::with_capacity(n);
            for (i, &t) in watch.watched(list.iter().enumerate()) {
                let let_go = (0..3).any(|k| gone.get(root(&mut parent, (3 * i + k) as u32) as usize).copied().unwrap_or(false));
                if !let_go {
                    kept.push(t);
                }
            }
            watch.check()?;
            list = kept;
            continue;
        }
        // no vertex of several runs: the largest piece (the first of equal ones)
        let mut size = vec![0u32; n];
        for i in watch.indices(n) {
            let r = root(&mut piece, i as u32);
            if let Some(s) = size.get_mut(r as usize) {
                *s += 1;
            }
        }
        watch.check()?;
        let largest = watch.indices(n).fold(0usize, |best, i| if size[i] > size[best] { i } else { best });
        let mut kept = Vec::with_capacity(n);
        for (i, &t) in watch.watched(list.iter().enumerate()) {
            if root(&mut piece, i as u32) as usize == largest {
                kept.push(t);
            }
        }
        watch.check()?;
        list = kept;
        break;
    }
    watch.check()?;
    list.extend(flat);
    list.sort_unstable();
    Ok(list)
}
