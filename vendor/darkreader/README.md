# Dark Reader 4.9.135

The engine behind Settings › Appearance › Dark Reader. MIT, see `LICENSE`. Nothing here is edited:
`crates/baa-web/src/core_host/dark.rs` wraps `darkreader.js` so that it leaves no global in the
page, and reads the `.config` files as Dark Reader's own background page does.

| File | From | sha256 |
|---|---|---|
| `darkreader.js`, `LICENSE` | npm `darkreader@4.9.135` (`npm pack darkreader@4.9.135`) | `6bc5cb7bc3dd4014902a73898cfad95e07474755d64abbfe9e7bac02c2f59937` |
| `dynamic-theme-fixes.config` | `src/config/` of github.com/darkreader/darkreader at tag `v4.9.135` (`dbf2a102`) | `22fdb020a8ddba7e1f105a535ed44b532bf63510484c06bf0999c82e5a0ac23a` |
| `inversion-fixes.config` | same | `c7f6a54ded98634f924dd8dac3eddf958298b369a17fd2878ee03e1fbb04cc9e` |
| `static-themes.config` | same | `0f59e9aaef1e5e8956455ca2f7e219224f51596e3359705f2865a76e9888b1ad` |
| `detector-hints.config` | same | `4dfd9cd6ca8cd043dc20db6a5befea56e72a6cb61449fcc60afc722c008fb6d0` |
| `dark-sites.config` | same | `f64fa15882d64e3527aab1d5b91d6034fa90ddeaba9221a1009070f4381fcfe1` |

To take a newer release: replace all seven files from one version, update this table, and run
`cargo test -p baa-model -p baa-web dark`. The tests fail if a config has a URL pattern the Rust
matcher does not read (a regular expression) or if the library no longer loads the way the wrapper
expects.
