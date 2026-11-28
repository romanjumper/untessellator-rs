# Extended test set

Meshes without labels or original CAD, run by `ci/deep-check.sh` (`extended_against_the_baseline` in
`tests/regression.rs`). Each is measured the way `SampleBracket` is: group and type counts, distance from the fitted
surfaces and the area on them, against `ci/extended-baseline.tsv`. The files are checked against
`ci/extended.sha256`; don't modify them.

## gears/

**STL Hardware Parts - Gears** by STL_Hardware_Parts on Thingiverse: <https://www.thingiverse.com/thing:6993491>.
Licensed under Creative Commons Attribution-ShareAlike (see `gears/LICENSE.txt`); `gears/README.txt` is the original
notice. The 17 STL files are unchanged apart from their extension (`.STL` to `.stl`); the original's `.3mf` print
plate, which holds the same gears, is left out.

These files stay under their own license, not the repository's MIT license.
