pub const ICON_SVG_VIEWBOX: &str = "0 0 64 64";

pub const APPLICATION_ICONS: [&str; 23] = [
    "nepos-explorer",
    "nepos-settings",
    "nepos-control-panel",
    "nepos-store",
    "nepos-browser",
    "nepos-writer",
    "nepos-sheet",
    "nepos-presentation",
    "nepos-database",
    "nepos-media-player",
    "nepos-image-editor",
    "nepos-terminal",
    "nepos-calculator",
    "nepos-calendar",
    "nepos-clock",
    "nepos-camera",
    "nepos-gallery",
    "nepos-mail",
    "nepos-security",
    "nepos-update-center",
    "nepos-network-manager",
    "nepos-task-manager",
    "nepos-recovery",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssetValidationError {
    MissingViewBox,
    Script,
    ExternalReference,
    EventHandler,
}

pub fn validate_application_svg(svg: &str) -> Result<(), AssetValidationError> {
    if !svg.contains("viewBox=\"0 0 64 64\"") {
        return Err(AssetValidationError::MissingViewBox);
    }
    if contains_ascii_ignore_case(svg, "<script") {
        return Err(AssetValidationError::Script);
    }
    if contains_ascii_ignore_case(svg, "href=\"http://")
        || contains_ascii_ignore_case(svg, "href=\"https://")
        || contains_ascii_ignore_case(svg, "href='http://")
        || contains_ascii_ignore_case(svg, "href='https://")
    {
        return Err(AssetValidationError::ExternalReference);
    }
    if contains_ascii_ignore_case(svg, " onload=")
        || contains_ascii_ignore_case(svg, " onclick=")
    {
        return Err(AssetValidationError::EventHandler);
    }
    Ok(())
}

fn contains_ascii_ignore_case(text: &str, needle: &str) -> bool {
    let text = text.as_bytes();
    let needle = needle.as_bytes();
    text.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle)
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_catalog_is_complete_and_svg_validator_rejects_external_content() {
        assert_eq!(APPLICATION_ICONS.len(), 23);
        assert_eq!(APPLICATION_ICONS[0], "nepos-explorer");
        assert_eq!(
            validate_application_svg("<svg viewBox=\"0 0 64 64\"><rect/></svg>"),
            Ok(())
        );
        assert_eq!(
            validate_application_svg("<svg viewBox=\"0 0 64 64\" onload=\"x\"></svg>"),
            Err(AssetValidationError::EventHandler)
        );
    }
}
