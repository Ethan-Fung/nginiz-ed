use ui::{Icon, IconSize, prelude::*};

use crate::model::RunType;

pub(crate) const RUN_TYPE_TITLE_ICON_SIDE: f32 = 20.;
pub(crate) const RUN_TYPE_GROUP_ICON_SIDE: f32 = 20.;
pub(crate) const RUN_TYPE_ENTRY_ICON_SIDE: f32 = 18.;
pub(crate) const RUN_TYPE_MENU_ICON_SIDE: f32 = 18.;
pub(crate) const RUN_TYPE_TAB_ICON_SIDE: f32 = 16.;
pub(crate) const RUN_ACTION_ICON_SIDE: f32 = 20.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunActionIcon {
    Run,
    Rerun,
    Debug,
    Stop,
}

impl RunActionIcon {
    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Run => "icons/color/run/play.svg",
            Self::Rerun => "icons/color/run/rerun.svg",
            Self::Debug => "icons/color/run/debug.svg",
            Self::Stop => "icons/color/run/stop.svg",
        }
    }
}

pub(crate) fn type_icon_path(kind: RunType) -> &'static str {
    match kind {
        RunType::Command => "icons/color/run/command.svg",
        RunType::Npm => "icons/color/run/npm.svg",
        RunType::SpringBoot => "icons/color/run/spring_boot.svg",
    }
}

pub(crate) fn icon_size(side: f32) -> IconSize {
    IconSize::Custom(rems_from_px(side))
}

pub(crate) fn type_icon(kind: RunType, side: f32) -> Icon {
    Icon::from_path(type_icon_path(kind)).size(icon_size(side))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn colored_run_icons_exist_for_every_type_and_action() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut paths = vec![
            type_icon_path(RunType::Command),
            type_icon_path(RunType::Npm),
            type_icon_path(RunType::SpringBoot),
            RunActionIcon::Run.path(),
            RunActionIcon::Rerun.path(),
            RunActionIcon::Debug.path(),
            RunActionIcon::Stop.path(),
        ];
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), 7);
        for path in paths {
            assert!(path.starts_with("icons/color/run/"));
            let asset = assets.join(path);
            let contents = std::fs::read_to_string(&asset)
                .unwrap_or_else(|error| panic!("failed to read {asset:?}: {error}"));
            assert!(contents.contains("<svg"));
            assert!(
                contents.contains("fill=\"#")
                    || contents.contains("stroke=\"#")
                    || contents.contains("linearGradient"),
                "{path} should carry site colors instead of relying on the theme foreground"
            );
            assert!(!contents.contains("currentColor"));
            assert!(!contents.contains("\"black\""));
        }
    }

    #[test]
    fn run_configuration_type_icons_use_consistent_compact_sizes() {
        // Surface-specific sizes keep type marks legible without crowding rows or tabs.
        assert_eq!(RUN_TYPE_TITLE_ICON_SIDE, 20.);
        assert_eq!(RUN_ACTION_ICON_SIDE, 20.);
        assert_eq!(RUN_TYPE_GROUP_ICON_SIDE, 20.);
        assert_eq!(RUN_TYPE_ENTRY_ICON_SIDE, 18.);
        assert_eq!(RUN_TYPE_MENU_ICON_SIDE, 18.);
        assert_eq!(RUN_TYPE_TAB_ICON_SIDE, 16.);
    }
}
