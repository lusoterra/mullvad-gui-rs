# Vendored Mullvad crates

These seven crates are vendored verbatim (manifests de-inherited from the
upstream workspace so they can be workspace members here) from
<https://github.com/mullvad/mullvadvpn-app> at the `2026.6` stable release
tag (matching the daemon version this GUI targets), GPL-3.0-or-later (see
`LICENSE.md` in this directory):

- `mullvad-management-interface` - typed gRPC client for the daemon management interface
- `mullvad-types` (+ `intersection-derive`) - settings, relay list, account/device types
- `mullvad-paths` - daemon RPC socket / settings paths
- `mullvad-version` - product version string (reads `dist-assets/*-version*.txt`)
- `talpid-types` - low-level tunnel/net types

`dist-assets/` contains only the two version text files read by
`mullvad-version`'s build script.

To update, re-copy the crates from a newer upstream snapshot and re-apply
the manifest de-inheritance (explicit `edition`/`rust-version`/`license`/
`repository` and dependency versions instead of `*.workspace = true`).
