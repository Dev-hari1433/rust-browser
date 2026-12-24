# servo-default-resources 0.9.0, patched

A copy of [servo-default-resources 0.9.0](https://crates.io/crates/servo-default-resources/0.9.0)
under the Mozilla Public License 2.0. `[patch.crates-io]` in the workspace's `Cargo.toml` puts
it in place of the original.

Only two pages differ: `badcert.html`, the warning about a certificate that is not trusted,
and `neterror.html`, for pages that could not be loaded. The originals are bare text meant
for developers.
