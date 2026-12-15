# Glossary: the NG walk and its fits

The words for `painting/explore_ng.rs` (the NG walk, RFC 0001) and `fit_ng.rs` (its fits, RFC 0003): one name for each
thing, in talk, comments and code. The classic walk and the painting keep their own.

## Finding facets

| Term | Meaning | In the code |
|---|---|---|
| region | every facet the walk has joined, in join order | `Walk::region` |
| scouting | searching without a surface: the open neighbour nearest the seed joins next | the frontier loop of `run`, `Via::Scouted` |
| following | searching along a surface: the open neighbour of a hypothesis's bin nearest its surface joins next | `follow`, `Via::Followed` |
| gate | whether the walk may step from a facet to its neighbour: by a trusted hypothesis's hold test where one's bin holds the facet stepped from, else by how alike the two are | `gate_shut`, `steps::Gate` |
| soft barrier | a step whose gate is shut: it waits, its gate tried again as hypotheses change | `Walk::soft`, `reopen` |
| crossing | the soft barrier nearest the seed taken all the same, with nothing left to scout | `Via::Crossed`, `may_cross` |

Scouting goes by likeness only until a bin is trusted: out of a trusted bin its gate is the surface's hold test.

## A facet against a surface

The surface holds the facet, never the other way round.

| Term | Meaning | In the code |
|---|---|---|
| hold test | whether a surface holds a facet within a limit: its corners, its edges' midpoints, how it faces | `miss` (why not), `holds` (at the base limit), `hold_test` (at a hypothesis's hold limit) |
| base limit | `SHORT_REACH` x the kind's tolerance, the same for every hypothesis of a kind | `base_limit` |
| hold limit | a hypothesis's own limit, from its fit's deviation, the wider the less certain the fit; never under the base limit, and never widened by a refit | `hold_limit` |

## Hypotheses

| Term | Meaning | In the code |
|---|---|---|
| hypothesis | a candidate surface of one kind, with its bin | `Hypothesis` |
| bin | the region's facets a hypothesis holds | `Hypothesis::bin` |
| orphan | a region facet no open hypothesis holds | `Walk::orphans` |
| piece | a connected part of a set of facets; the home piece holds the facet a hypothesis was born on, the seed piece the seed | `piece` |

## Fitting

| Term | Meaning | In the code |
|---|---|---|
| fit | a surface of one kind computed from facets, with no verdict on it | `fit_ng::fit_region_why` |
| fit check | the verdict on a fit: it is plausible, cuts no facet and holds every facet it was given | the second half of `try_fit` |
| try fit | the facets show enough of the kind, then a fit, then its fit check | `try_fit` |
| birth | a try fit on facets no hypothesis holds, a new hypothesis made of it | `spawn`, `born` |
| refit | a try fit of a hypothesis's own kind on its bin as it is now | `refit` |
| retest | the hold test of the whole region against a hypothesis's new surface, its bin made again | `retest` |
| final fit | the winner's last try fit, on its seed piece | `winner` |

Not used: "fit holds". Say hold test for one facet, fit check for a whole fit.

## How sure a hypothesis is

| Term | Meaning | In the code |
|---|---|---|
| deviation | the farthest corner, off the surface, of the facets a fit was made on | `Hypothesis::dev` |
| uncertainty, U | how well a fit's points fix its surface: 1 barely, 0 beyond doubt | `fit_ng::Uncertainty` |
| trusted | U under `TRUSTED_U` (0.1): its hold test decides the gate out of its bin | `gate_shut` |
| sure | U at `SURE_U` (0.5) or less: it may win unproven | `best_candidate` |
| proven | the kind's shape shows in its facets (the profile circle, the largest arc): apart from U | `proven` |
