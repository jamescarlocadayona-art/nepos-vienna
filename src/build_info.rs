#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildChannel {
    Development,
    Beta,
    ReleaseCandidate,
    Stable,
}

impl BuildChannel {
    pub const fn display_name(self) -> Option<&'static str> {
        match self {
            Self::Development => Some("DEVELOPMENT"),
            Self::Beta => Some("BETA"),
            Self::ReleaseCandidate => Some("RC"),
            Self::Stable => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BuildMetadata {
    pub version: &'static str,
    pub channel: BuildChannel,
    pub build_number: &'static str,
}

impl BuildMetadata {
    pub fn current() -> Self {
        let channel = match env!("NEPOS_BUILD_CHANNEL") {
            "development" => BuildChannel::Development,
            "beta" => BuildChannel::Beta,
            "rc" => BuildChannel::ReleaseCandidate,
            "stable" => BuildChannel::Stable,
            _ => unreachable!("build script accepted an invalid NepOS build channel"),
        };
        Self {
            version: env!("CARGO_PKG_VERSION"),
            channel,
            build_number: env!("NEPOS_BUILD_NUMBER"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_build_metadata_uses_package_version_and_channel_policy() {
        assert_eq!(BuildMetadata::current().version, env!("CARGO_PKG_VERSION"));
        assert_eq!(
            BuildMetadata::current().build_number,
            env!("NEPOS_BUILD_NUMBER")
        );
        let expected = match env!("NEPOS_BUILD_CHANNEL") {
            "development" => BuildChannel::Development,
            "beta" => BuildChannel::Beta,
            "rc" => BuildChannel::ReleaseCandidate,
            "stable" => BuildChannel::Stable,
            _ => panic!("test received an invalid build channel"),
        };
        assert_eq!(BuildMetadata::current().channel, expected);
        assert_eq!(
            BuildChannel::Development.display_name(),
            Some("DEVELOPMENT")
        );
        assert_eq!(BuildChannel::Beta.display_name(), Some("BETA"));
        assert_eq!(BuildChannel::ReleaseCandidate.display_name(), Some("RC"));
        assert_eq!(BuildChannel::Stable.display_name(), None);
    }
}
