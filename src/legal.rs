pub const SOFTWARE_LICENSE: &str = "Apache-2.0";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LegalDocument {
    pub title: &'static str,
    pub offline_path: &'static str,
}

pub const LEGAL_DOCUMENTS: [LegalDocument; 5] = [
    LegalDocument {
        title: "Software License",
        offline_path: "LICENSE",
    },
    LegalDocument {
        title: "End User License Agreement",
        offline_path: "docs/legal/EULA.md",
    },
    LegalDocument {
        title: "Terms of Use",
        offline_path: "docs/legal/TERMS.md",
    },
    LegalDocument {
        title: "Privacy Policy",
        offline_path: "docs/legal/PRIVACY.md",
    },
    LegalDocument {
        title: "Third-Party Licenses",
        offline_path: "THIRD_PARTY_LICENSES.md",
    },
];

pub const fn document_count() -> usize {
    LEGAL_DOCUMENTS.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_catalog_contains_required_offline_documents() {
        assert_eq!(SOFTWARE_LICENSE, "Apache-2.0");
        assert_eq!(document_count(), 5);
        assert_eq!(LEGAL_DOCUMENTS[0].title, "Software License");
        assert_eq!(LEGAL_DOCUMENTS[4].offline_path, "THIRD_PARTY_LICENSES.md");
    }
}
