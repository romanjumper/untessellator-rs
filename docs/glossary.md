# Glossary: the NG walk and its fits

The words for `painting/explore_ng.rs` (the NG walk, RFC 0001) and `fit_ng.rs` (its fits, RFC 0003): one name for each
thing, in talk, comments and code. The classic walk and the painting keep their own.

## Finding facets

| Term | Meaning | In the code |
|---|---|---|
| scouting | searching without a surface: the open neighbour of the least cost (near the seed, alike the facet beside it) joins next, up to 96 of them. It comes first: no surface is tried before it is done | `scouting`, `Scout` |
| region scouted | the facets scouting took, in join order; no hypothesis's surface has a say in it, and every birth is on facets of it | `Scout::region` |
| following | searching along a surface: of the open neighbours of a hypothesis's bin it holds, the one costing least joins next | `follow` |
| cost | what orders following's candidates: how far off the surface a facet lies, in the hold limit, + a weight by the hypothesis's level × (1 − its likeness to the bin's facet beside it). It orders only; the hold test says whether one joins | `cost` |
| scouting's cost | what orders scouting, the least first: a facet's distance from the seed × 100^(1 − its likeness to the facet beside it); no facet is shut out by it | `scout_cost`, `UNLIKE_FARTHER` |
| settled | said of a kind: one of it is likely, or it was a misfit `BIRTH_TRIES` times on the facets scouted. No hypothesis grows before every kind is settled | `settle`, `pending` |
| round | every kind settled, then every kind's hypothesis followed, the cheapest to fit first, with no hold limit past the round's cap: 10 × the tolerance, then ten times wider each round | `rounds`, `ROUND_WIDER` |
| clear winner | the best once every kind had its turn in a round, proven and likely, holding the first 48 facets scouted, that no surface of a wider round is likely to beat: the walk ends | `clear`, `CLEAR_FACETS` |
| pass | the first 12, 24, 48, then 96 facets scouted, a kind's births tried on each in turn until it is settled | `PASSES` |

Scouting and each hypothesis's following go on apart: neither sees what the other took.

## A facet against a surface

The surface holds the facet, never the other way round.

| Term | Meaning | In the code |
|---|---|---|
| hold test | whether a surface holds a facet within a limit: its corners, its edges' midpoints, how it faces | `miss` (why not), `holds` (at the base limit) |
| base limit | `SHORT_REACH` x the kind's tolerance, the same for every hypothesis of a kind | `base_limit` |
| hold limit | a hypothesis's own limit, 1.1 × its fit's deviation (at least the kind's tolerance), twice as much for each fork; never past the round's cap, nor `LIMIT_DIAG` (30) × the diagonal's tolerance (3e-4 × the diagonal); it never widens but at a fork | `hold_limit` |

## Hypotheses

| Term | Meaning | In the code |
|---|---|---|
| hypothesis | a candidate surface of one kind, with its bin | `Hypothesis` |
| bin | the region a hypothesis grew for itself: one piece, the seed in it, each facet held by its surface; bins may share facets | `Hypothesis::bin` |
| noise | how far a hypothesis's facets bend otherwise than its surface across their edges (degrees): the mean over the edges it took, begun at 5 as if one edge had shown it; a facet joins only across an edge bending by at most 4 × as much (at least 4), and what the mesh's rounding may turn the two | `Autonoise`, `Missed::Bend` |
| finished | a hypothesis with nothing left beside its bin within its hold limit | `State::Starved` |
| fork | a hypothesis going on from a finished one: its bin, a surface fitted on all of it, a hold limit twice as wide, up to the round's cap; rejected, the last of its line, when its area grew by a smaller factor than its deviation | `fork`, `FORK_WIDER`, `outweighed` |
| line | a hypothesis and its forks, each from the one before; all but a rejected fork stay open, to be compared at the end | `follow` |
| off per facet | what hypotheses are compared by: how far the farthest corner of its bin lies off its surface (at least the tolerance) ÷ the facets in its bin; of the likely ones, or with none of the possible, the least wins, so one farther off wins only if it holds more facets by a larger factor; equal, the simpler kind | `Candidate::per_facet` |

## Fitting

| Term | Meaning | In the code |
|---|---|---|
| fit | a surface of one kind computed from facets, with no verdict on it | `fit_ng::fit_region_why` |
| fit check | the verdict on a fit: it is plausible, cuts no facet and holds every facet it was given | the second half of `try_fit` |
| try fit | the facets show enough of the kind, then a fit, then its fit check | `try_fit` |
| birth | a try fit on facets scouted (all of them, then fewer from the seed on), a new hypothesis made of it | `births`, `born` |
| refit | a try fit of a hypothesis's own kind on its bin as it is now: each time the bin doubles, and at a fork | `refit`, `fork` |
| final fit | the winner's last try fit, on its bin | `winner` |

Not used: "fit holds". Say hold test for one facet, fit check for a whole fit.

## How sure a hypothesis is

| Term | Meaning | In the code |
|---|---|---|
| deviation | the farthest corner, off the surface, of the facets a fit was made on | `Hypothesis::dev` |
| seen | what a bin's points show of the hypothesis's surface: the places they take along its curvature, their effective count (as many as they are when evenly spread) and the arc they span; a plane's: its facets | `fit_ng::Seen`, `Hypothesis::seen` |
| measuring | what is seen taken again on the bin as following grows it, the surface staying: no fit | `measure`, `MEASURE_GROWTH` |
| level | how likely a hypothesis is what its facets are of, by a rule of each kind's own on its places, their arc and its proof; the walk decides by it alone. **Very unlikely**: never wins. **Possible** (its facets leave its shape open): wins only where none is likelier. **Likely**, **highly likely**: compared by off per facet, its kind settled | `certainty::Certainty`, `certainty` |
| proven | the kind's shape shows in its facets (the profile circle, the largest arc): apart from its places | `proven` |
