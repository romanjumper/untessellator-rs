# Glossary: the NG walk and its fits

The words for `painting/explore_ng.rs` (the NG walk, RFC 0001) and `fit_ng.rs` (its fits, RFC 0003): one name for each
thing, in talk, comments and code. The classic walk and the painting keep their own.

## Finding facets

| Term | Meaning | In the code |
|---|---|---|
| scouting | searching without a surface: the open neighbour nearest the seed joins next, until every kind is decided | `scouting`, `Scout` |
| region scouted | the facets scouting took, in join order; no hypothesis's surface has a say in it, and every birth is on facets of it | `Scout::region` |
| following | searching along a surface: the open neighbour of a hypothesis's bin nearest its surface joins next | `follow`, `Via::Followed` |
| gate | whether a step from a facet to its neighbour is open. Scouting: the two are alike. Following: the two are alike, or the hypothesis is trusted (its hold test, asked anyway, is then enough) | `alike`, `gate_shut`, `steps::Gate` |
| soft barrier | a step whose gate is shut: it waits while any open one is left | `Scout::soft`, `shut` in `follow` |
| crossing | the nearest soft barrier taken all the same, with no open step left. Scouting: always. Following: by a sure hypothesis, or onto a facet held within the base limit | `Via::Crossed` |
| decided | said of a kind: one of it is being followed, or is sure; or it was a misfit `BIRTH_TRIES` times on the facets scouted | `pending` (not yet decided) |

Scouting and each hypothesis's following go on apart: neither sees what the other took.

## A facet against a surface

The surface holds the facet, never the other way round.

| Term | Meaning | In the code |
|---|---|---|
| hold test | whether a surface holds a facet within a limit: its corners, its edges' midpoints, how it faces | `miss` (why not), `holds` (at the base limit) |
| base limit | `SHORT_REACH` x the kind's tolerance, the same for every hypothesis of a kind | `base_limit` |
| hold limit | a hypothesis's own limit, from its fit's deviation, the wider the less certain the fit; never under the base limit, and never widened by a refit | `hold_limit` |

## Hypotheses

| Term | Meaning | In the code |
|---|---|---|
| hypothesis | a candidate surface of one kind, with its bin | `Hypothesis` |
| bin | the region a hypothesis grew for itself: one piece, the seed in it, each facet held by its surface; bins may share facets | `Hypothesis::bin` |
| starved | a hypothesis with nothing left to follow, until it is fitted again | `State::Starved` |

## Fitting

| Term | Meaning | In the code |
|---|---|---|
| fit | a surface of one kind computed from facets, with no verdict on it | `fit_ng::fit_region_why` |
| fit check | the verdict on a fit: it is plausible, cuts no facet and holds every facet it was given | the second half of `try_fit` |
| try fit | the facets show enough of the kind, then a fit, then its fit check | `try_fit` |
| birth | a try fit on facets scouted (all of them, then fewer from the seed on), a new hypothesis made of it | `births`, `born` |
| refit | a try fit of a hypothesis's own kind on its bin as it is now | `refit` |
| final fit | the winner's last try fit, on its bin | `winner` |

Not used: "fit holds". Say hold test for one facet, fit check for a whole fit.

## How sure a hypothesis is

| Term | Meaning | In the code |
|---|---|---|
| deviation | the farthest corner, off the surface, of the facets a fit was made on | `Hypothesis::dev` |
| uncertainty, U | how well a fit's points fix its surface: 1 barely, 0 beyond doubt | `fit_ng::Uncertainty` |
| trusted | U under `TRUSTED_U` (0.1): its hold test alone decides its gate | `gate_shut` |
| sure | U at `SURE_U` (0.5) or less: it may win unproven | `best_candidate` |
| proven | the kind's shape shows in its facets (the profile circle, the largest arc): apart from U | `proven` |
