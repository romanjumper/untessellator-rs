# Glossary: the NG walk and its fits

The words for `painting/explore_ng.rs` (the NG walk, RFC 0001) and `fit_ng.rs` (its fits, RFC 0003): one name for each
thing, in talk, comments and code. The classic walk and the painting keep their own.

## Finding facets

| Term | Meaning | In the code |
|---|---|---|
| scouting | searching without a surface: the open neighbour nearest the seed joins next, in passes, until every kind is settled | `scouting`, `Scout` |
| region scouted | the facets scouting took, in join order; no hypothesis's surface has a say in it, and every birth is on facets of it | `Scout::region` |
| following | searching along a surface: of the open neighbours of a hypothesis's bin it holds, the one costing least joins next | `follow` |
| cost | what orders following's candidates: how far off the surface a facet lies, in the hold limit, + U × (1 − its likeness to the bin's facet beside it). It orders only; the hold test says whether one joins | `cost` |
| gate | scouting's only: whether a step from a facet to its neighbour is open, the two alike (`ALIKE`) | `alike` |
| soft barrier | a step of scouting whose gate is shut: it waits while any open one is left | `Scout::soft` |
| crossing | scouting the soft barrier nearest the seed all the same, with no open step left | `scouting` |
| settled | said of a kind: one of it is sure, or it was a misfit `BIRTH_TRIES` times on the facets scouted. No hypothesis grows before every kind is, or scouting can go no further | `pending` (not yet settled) |
| pass | a stretch of scouting, up to 12, 24, 48, then 96 facets, the births tried at its end | `PASSES` |

Scouting and each hypothesis's following go on apart: neither sees what the other took.

## A facet against a surface

The surface holds the facet, never the other way round.

| Term | Meaning | In the code |
|---|---|---|
| hold test | whether a surface holds a facet within a limit: its corners, its edges' midpoints, how it faces | `miss` (why not), `holds` (at the base limit) |
| base limit | `SHORT_REACH` x the kind's tolerance, the same for every hypothesis of a kind | `base_limit` |
| hold limit | a hypothesis's own limit, from its fit's deviation, the wider the less certain the hypothesis is now; never under the base limit, never past `LIMIT_DIAG` (30) × the diagonal's tolerance (3e-4 × the diagonal); it never widens but at a fork | `hold_limit` |

## Hypotheses

| Term | Meaning | In the code |
|---|---|---|
| hypothesis | a candidate surface of one kind, with its bin | `Hypothesis` |
| bin | the region a hypothesis grew for itself: one piece, the seed in it, each facet held by its surface; bins may share facets | `Hypothesis::bin` |
| finished | a hypothesis with nothing left beside its bin within its hold limit | `State::Starved` |
| fork | a hypothesis going on from a finished one: its bin, a surface fitted on all of it, a hold limit twice as wide; five in a line at most | `fork`, `FORKS` |
| line | a hypothesis and its forks, each from the one before; the largest bin whose farthest corner stays within 2 × the first's stands for it, the others outgrown | `stand`, `LEAP` |
| overtaken | ended by another that finished first with U under 0.1 and more than half the mesh's facets; a simpler kind never is | `overtake`, `finished` |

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
| uncertainty, U | how well a bin's points fix the hypothesis's surface: 1 barely, 0 beyond doubt | `fit_ng::Uncertainty`, `Hypothesis::unc` |
| measuring | U taken again on the bin as following grows it, the surface staying: no fit | `measure`, `MEASURE_GROWTH` |
| sure | U at `SURE_U` (0.5) or less: it may win unproven | `best_candidate` |
| proven | the kind's shape shows in its facets (the profile circle, the largest arc): apart from U | `proven` |
