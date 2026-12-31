# mullvad-gui-rs

A native Linux GUI for the [Mullvad VPN](https://mullvad.net) daemon, built
with [GPUI](https://gpui.rs) in Rust. It is a drop-in replacement for the
official Electron GUI: no Electron, no Chromium, no webview, no Node - just
talk to the already-running `mullvad-daemon` over its gRPC management
interface, exactly like `mullvad-cli` does.

Everything else stays stock Mullvad: the daemon, the CLI, tunnel/routing/
firewall logic, and the per-user `gui_settings.json` are untouched. The
icons, fonts, branding and world-map geometry are taken from the upstream
app so it looks and behaves the same.

**License:** AGPL-3.0-or-later for this GUI. The vendored Mullvad client
crates under `vendor/mullvad/` are GPL-3.0-or-later (see that directory's
`LICENSE.md`); Mullvad upstream is GPL-3.0-or-later.

> This is an independent project, not affiliated with Mullvad VPN AB. You
> still need the official `mullvad-daemon` service installed and running.

## Status

Linux only (Wayland and X11). Feature-complete GUI replacement:

- Launch/login/create-account flows, account history, too-many-devices and
  device-revoked handling
- Main view with a 2D world map plotted at the real coordinates of every
  relay city, live tunnel state, connect/disconnect/reconnect
- Location selection: search, recents, custom lists (create/edit/add
  locations), country/city/relay picking, ownership/provider filters
- Settings: VPN (allow-LAN, lockdown, quantum-resistance, IPv6, IP version,
  MTU, WireGuard key rotation), DNS blockers + custom DNS, DAITA, multihop
  (incl. entry location/filter), anti-censorship/obfuscation port pickers,
  kill-switch info page
- Linux split tunneling (launch `.desktop` apps and running binaries
  through `mullvad-exclude`, browse for binaries, manage excluded PIDs)
- API access methods (built-in + custom SOCKS5/Shadowsocks, test/save)
- Account page (device, account number copy, paid-until, voucher redeem,
  buy-more-credit via daemon-issued auth token), manage devices
- App info (version, beta channel, update check/changelog), server IP
  overrides, settings JSON import/export/reset, problem reports (through
  `mullvad-problem-report`)
- System tray (StatusNotifierItem via `ksni`): animated lock icon, tooltip
  with location, connect/disconnect/reconnect/quit menu, click to toggle,
  close-window-to-tray, single-instance activation, autostart (same
  `~/.config/autostart/mullvad-vpn.desktop` entry as upstream)
- Desktop notifications for connection-state changes

Known limitations (v1):

- English UI only (language screen stores the upstream locale choices;
  translations from the upstream `.po` files are not wired up yet)
- No in-app upgrade installer flow on Linux (upstream doesn't spawn one
  either; use your package manager - `Version` info still shows in App info)
- The map is a static 2D equirectangular projection (the upstream animated
  WebGL globe is not reproduced; city positions are exact)

## Building

Requires a Mullvad v2026.x-era daemon for the full settings schema, plus
GPUI's Linux system dependencies (Arch): `wayland`, `libxkbcommon`,
`libxkbcommon-x11`, `fontconfig`, `vulkan-icd-loader`, `libxcb`, `pkgconf`,
a Rust toolchain >= 1.100, and `xdg-desktop-portal` (+ a backend) for file
pickers.

```sh
cargo build --release
./target/release/mullvad-gui-rs
```

The vendored upstream crates in `vendor/mullvad/` are built as workspace
members (`default-members` ensures a plain `cargo build` only builds the
GUI). See `vendor/mullvad/README-vendored.md` for provenance/update notes.

## How it works

```
GPUI views (this crate)
   |  DaemonCmd (tokio mpsc)
   v
daemon bridge thread (tokio)
   |  mullvad-management-interface (vendored, typed gRPC client)
   v
mullvad-daemon  (stock, unchanged)

ksni tray thread  --TrayAction/TrayState-->  GPUI event loops
```

The daemon remains the single source of truth: every settings change is
confirmed back through the daemon event stream, like the Electron app.
