//! Embedded static assets (icons and illustrations taken from the upstream
//! Electron app, GPL-3.0-or-later) served through GPUI's `AssetSource`.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

pub struct Assets;

fn load(path: &str) -> Option<Cow<'static, [u8]>> {
    if path == "images/logo-icon.png" {
        return Some(Cow::Borrowed(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/logo-icon.png"
        ))));
    }
    if path == "images/world.png" {
        // Rasterized at build time by build.rs from Mullvad's geo assets.
        return Some(Cow::Borrowed(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/world.png"
        ))));
    }
    Some(match path {
        "icons/icon-account-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-account-circle.svg"))
        }
        "icons/icon-add-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-add-circle.svg"))
        }
        "icons/icon-add.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-add.svg")),
        "icons/icon-alert-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-alert-circle.svg"))
        }
        "icons/icon-alert.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-alert.svg")),
        "icons/icon-checkbox-checkmark.svg" => Cow::Borrowed(include_bytes!(
            "../assets/icons/icon-checkbox-checkmark.svg"
        )),
        "icons/icon-checkmark-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-checkmark-circle.svg"))
        }
        "icons/icon-checkmark.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-checkmark.svg"))
        }
        "icons/icon-chevron-down-circle.svg" => Cow::Borrowed(include_bytes!(
            "../assets/icons/icon-chevron-down-circle.svg"
        )),
        "icons/icon-chevron-down.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-chevron-down.svg"))
        }
        "icons/icon-chevron-left-circle.svg" => Cow::Borrowed(include_bytes!(
            "../assets/icons/icon-chevron-left-circle.svg"
        )),
        "icons/icon-chevron-left.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-chevron-left.svg"))
        }
        "icons/icon-chevron-right-circle.svg" => Cow::Borrowed(include_bytes!(
            "../assets/icons/icon-chevron-right-circle.svg"
        )),
        "icons/icon-chevron-right.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-chevron-right.svg"))
        }
        "icons/icon-chevron-up-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-chevron-up-circle.svg"))
        }
        "icons/icon-chevron-up.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-chevron-up.svg"))
        }
        "icons/icon-copy.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-copy.svg")),
        "icons/icon-cross-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-cross-circle.svg"))
        }
        "icons/icon-cross.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-cross.svg")),
        "icons/icon-device.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-device.svg")),
        "icons/icon-edit-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-edit-circle.svg"))
        }
        "icons/icon-edit.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-edit.svg")),
        "icons/icon-external.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-external.svg"))
        }
        "icons/icon-filter-active.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-filter-active.svg"))
        }
        "icons/icon-filter-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-filter-circle.svg"))
        }
        "icons/icon-filter-overridden-active.svg" => Cow::Borrowed(include_bytes!(
            "../assets/icons/icon-filter-overridden-active.svg"
        )),
        "icons/icon-filter-overridden.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-filter-overridden.svg"))
        }
        "icons/icon-filter.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-filter.svg")),
        "icons/icon-grabber.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-grabber.svg"))
        }
        "icons/icon-hide.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-hide.svg")),
        "icons/icon-history-remove.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-history-remove.svg"))
        }
        "icons/icon-info-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-info-circle.svg"))
        }
        "icons/icon-internet.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-internet.svg"))
        }
        "icons/icon-location-add.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-location-add.svg"))
        }
        "icons/icon-location.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-location.svg"))
        }
        "icons/icon-magic-multihop.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-magic-multihop.svg"))
        }
        "icons/icon-more-horizontal-circle.svg" => Cow::Borrowed(include_bytes!(
            "../assets/icons/icon-more-horizontal-circle.svg"
        )),
        "icons/icon-more-horizontal.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-more-horizontal.svg"))
        }
        "icons/icon-more-vertical-circle.svg" => Cow::Borrowed(include_bytes!(
            "../assets/icons/icon-more-vertical-circle.svg"
        )),
        "icons/icon-more-vertical.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-more-vertical.svg"))
        }
        "icons/icon-reconnect.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-reconnect.svg"))
        }
        "icons/icon-remove-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-remove-circle.svg"))
        }
        "icons/icon-search-circle.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-search-circle.svg"))
        }
        "icons/icon-search.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-search.svg")),
        "icons/icon-settings-filled.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-settings-filled.svg"))
        }
        "icons/icon-settings-partial.svg" => {
            Cow::Borrowed(include_bytes!("../assets/icons/icon-settings-partial.svg"))
        }
        "icons/icon-show.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-show.svg")),
        "icons/icon-trash.svg" => Cow::Borrowed(include_bytes!("../assets/icons/icon-trash.svg")),
        "images/logo-icon.svg" => Cow::Borrowed(include_bytes!("../assets/images/logo-icon.svg")),
        "images/logo-text.svg" => Cow::Borrowed(include_bytes!("../assets/images/logo-text.svg")),
        "images/daita-on-illustration.svg" => {
            Cow::Borrowed(include_bytes!("../assets/images/daita-on-illustration.svg"))
        }
        "images/daita-off-illustration.svg" => Cow::Borrowed(include_bytes!(
            "../assets/images/daita-off-illustration.svg"
        )),
        "images/multihop-illustration.svg" => {
            Cow::Borrowed(include_bytes!("../assets/images/multihop-illustration.svg"))
        }
        "images/multihop-always-illustration.svg" => Cow::Borrowed(include_bytes!(
            "../assets/images/multihop-always-illustration.svg"
        )),
        "images/multihop-when-needed-illustration.svg" => Cow::Borrowed(include_bytes!(
            "../assets/images/multihop-when-needed-illustration.svg"
        )),
        "images/multihop-never-illustration.svg" => Cow::Borrowed(include_bytes!(
            "../assets/images/multihop-never-illustration.svg"
        )),
        "images/entry-set-to-automatic-illustration.svg" => Cow::Borrowed(include_bytes!(
            "../assets/images/entry-set-to-automatic-illustration.svg"
        )),
        "images/separate-filters-illustration.svg" => Cow::Borrowed(include_bytes!(
            "../assets/images/separate-filters-illustration.svg"
        )),
        "images/location-marker-secure.svg" => Cow::Borrowed(include_bytes!(
            "../assets/images/location-marker-secure.svg"
        )),
        "images/location-marker-unsecure.svg" => Cow::Borrowed(include_bytes!(
            "../assets/images/location-marker-unsecure.svg"
        )),
        "images/spinner.svg" => Cow::Borrowed(include_bytes!("../assets/images/spinner.svg")),
        _ => return None,
    })
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(load(path))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let prefix = if path.is_empty() { "" } else { path };
        Ok(ALL_PATHS
            .iter()
            .filter(|p| p.starts_with(prefix))
            .map(|p| SharedString::from(*p))
            .collect())
    }
}

pub const ALL_PATHS: &[&str] = &[
    "icons/icon-account-circle.svg",
    "icons/icon-add-circle.svg",
    "icons/icon-add.svg",
    "icons/icon-alert-circle.svg",
    "icons/icon-alert.svg",
    "icons/icon-checkbox-checkmark.svg",
    "icons/icon-checkmark-circle.svg",
    "icons/icon-checkmark.svg",
    "icons/icon-chevron-down-circle.svg",
    "icons/icon-chevron-down.svg",
    "icons/icon-chevron-left-circle.svg",
    "icons/icon-chevron-left.svg",
    "icons/icon-chevron-right-circle.svg",
    "icons/icon-chevron-right.svg",
    "icons/icon-chevron-up-circle.svg",
    "icons/icon-chevron-up.svg",
    "icons/icon-copy.svg",
    "icons/icon-cross-circle.svg",
    "icons/icon-cross.svg",
    "icons/icon-device.svg",
    "icons/icon-edit-circle.svg",
    "icons/icon-edit.svg",
    "icons/icon-external.svg",
    "icons/icon-filter-active.svg",
    "icons/icon-filter-circle.svg",
    "icons/icon-filter-overridden-active.svg",
    "icons/icon-filter-overridden.svg",
    "icons/icon-filter.svg",
    "icons/icon-grabber.svg",
    "icons/icon-hide.svg",
    "icons/icon-history-remove.svg",
    "icons/icon-info-circle.svg",
    "icons/icon-internet.svg",
    "icons/icon-location-add.svg",
    "icons/icon-location.svg",
    "icons/icon-magic-multihop.svg",
    "icons/icon-more-horizontal-circle.svg",
    "icons/icon-more-horizontal.svg",
    "icons/icon-more-vertical-circle.svg",
    "icons/icon-more-vertical.svg",
    "icons/icon-reconnect.svg",
    "icons/icon-remove-circle.svg",
    "icons/icon-search-circle.svg",
    "icons/icon-search.svg",
    "icons/icon-settings-filled.svg",
    "icons/icon-settings-partial.svg",
    "icons/icon-show.svg",
    "icons/icon-trash.svg",
    "images/logo-icon.png",
    "images/logo-icon.svg",
    "images/logo-text.svg",
    "images/daita-on-illustration.svg",
    "images/daita-off-illustration.svg",
    "images/multihop-illustration.svg",
    "images/multihop-always-illustration.svg",
    "images/multihop-when-needed-illustration.svg",
    "images/multihop-never-illustration.svg",
    "images/entry-set-to-automatic-illustration.svg",
    "images/separate-filters-illustration.svg",
    "images/location-marker-secure.svg",
    "images/location-marker-unsecure.svg",
    "images/spinner.svg",
];

/// Embedded Open Sans faces (from the upstream app).
pub fn embedded_fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/OpenSans-Regular.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/OpenSans-Semibold.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/OpenSans-Bold.ttf").as_slice()),
    ]
}
