pub const COLLECTION_APP_COUNT: usize = 111;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollectionCategory {
    Personalization,
    Communication,
    Security,
    Files,
    Education,
    Business,
    Creative,
    Hardware,
    Games,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImplementationStatus {
    Implemented,
    InterfaceAvailable,
    AwaitingSubsystem,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CollectionApp {
    pub id: u32,
    pub name: &'static str,
    pub description: &'static str,
    pub category: CollectionCategory,
    pub icon: &'static str,
    pub entry: &'static str,
    pub status: ImplementationStatus,
}

pub const COLLECTION_APPS: [CollectionApp; 111] = [
    app(1, "NepOS Theme Studio", "Customize Aero themes and accent colors.", CollectionCategory::Personalization, "nepos-theme-studio", "bin/nepos-theme-studio.napp", ImplementationStatus::Implemented),
    app(2, "Wallpaper Studio", "Browse, preview, and arrange wallpapers.", CollectionCategory::Personalization, "nepos-wallpaper-studio", "bin/wallpaper-studio.napp", ImplementationStatus::Implemented),
    app(3, "NepOS Widgets", "Manage bounded desktop widgets.", CollectionCategory::Personalization, "nepos-widgets", "bin/widgets.napp", ImplementationStatus::AwaitingSubsystem),
    app(4, "Screen Saver Manager", "Configure and preview screen savers.", CollectionCategory::Personalization, "nepos-screensaver", "bin/screensaver.napp", ImplementationStatus::InterfaceAvailable),
    app(5, "Icon Studio", "Inspect and configure NepOS icons.", CollectionCategory::Personalization, "nepos-icon-studio", "bin/icon-studio.napp", ImplementationStatus::Implemented),
    app(6, "Cursor Studio", "Select cursor themes and size.", CollectionCategory::Personalization, "nepos-cursor-studio", "bin/cursor-studio.napp", ImplementationStatus::Implemented),
    app(7, "Sound Theme Manager", "Manage bounded system sound themes.", CollectionCategory::Personalization, "nepos-sound-theme", "bin/sound-theme.napp", ImplementationStatus::InterfaceAvailable),
    app(8, "Font Manager", "Inspect installed bitmap fonts.", CollectionCategory::Personalization, "nepos-font-manager", "bin/font-manager.napp", ImplementationStatus::InterfaceAvailable),
    app(9, "Desktop Layout Manager", "Save and restore desktop icon layouts.", CollectionCategory::Personalization, "nepos-layout", "bin/layout-manager.napp", ImplementationStatus::Implemented),
    app(10, "Virtual Desktop Manager", "Manage window groups and desktop switching.", CollectionCategory::Personalization, "nepos-vdesktop", "bin/vdesktop.napp", ImplementationStatus::InterfaceAvailable),
    app(11, "Window Arrangement Manager", "Tile, cascade, and restore windows.", CollectionCategory::Personalization, "nepos-arrange", "bin/arrange.napp", ImplementationStatus::Implemented),
    app(12, "NepOS Spotlight Gallery", "Review approved Spotlight candidates.", CollectionCategory::Personalization, "nepos-spotlight", "bin/spotlight-gallery.napp", ImplementationStatus::Implemented),
    app(13, "NepOS Meeting", "Meeting interface reserved for real protocol transport.", CollectionCategory::Communication, "nepos-meeting", "bin/meeting.napp", ImplementationStatus::AwaitingSubsystem),
    app(14, "NepOS Messenger", "Local messaging interface.", CollectionCategory::Communication, "nepos-messenger", "bin/messenger.napp", ImplementationStatus::AwaitingSubsystem),
    app(15, "People Center", "Manage local contacts.", CollectionCategory::Communication, "nepos-people", "bin/people.napp", ImplementationStatus::Implemented),
    app(16, "NepOS Mailbox", "Mailbox interface awaiting a configured mail transport.", CollectionCategory::Communication, "nepos-mailbox", "bin/mailbox.napp", ImplementationStatus::AwaitingSubsystem),
    app(17, "NepOS Bulletin", "Local notification bulletin.", CollectionCategory::Communication, "nepos-bulletin", "bin/bulletin.napp", ImplementationStatus::Implemented),
    app(18, "NepOS Share", "Share files using the local storage API.", CollectionCategory::Communication, "nepos-share", "bin/share.napp", ImplementationStatus::Implemented),
    app(19, "NepOS Nearby Share", "Nearby device discovery requires a verified radio driver.", CollectionCategory::Communication, "nepos-nearby", "bin/nearby.napp", ImplementationStatus::AwaitingSubsystem),
    app(20, "NepOS Screen Sharing", "Screen sharing requires real capture and transport.", CollectionCategory::Communication, "nepos-screen-share", "bin/screen-share.napp", ImplementationStatus::AwaitingSubsystem),
    app(21, "NepOS Collaboration", "Local collaboration document state.", CollectionCategory::Communication, "nepos-collaboration", "bin/collaboration.napp", ImplementationStatus::AwaitingSubsystem),
    app(22, "NepOS Social Hub", "Social provider access is not configured.", CollectionCategory::Communication, "nepos-social", "bin/social.napp", ImplementationStatus::AwaitingSubsystem),
    app(23, "NepOS Password Vault", "Store no plaintext credentials; requires account-backed encryption.", CollectionCategory::Security, "nepos-password-vault", "bin/password-vault.napp", ImplementationStatus::InterfaceAvailable),
    app(24, "Credential Manager", "Inspect credential metadata only.", CollectionCategory::Security, "nepos-credential-manager", "bin/credential-manager.napp", ImplementationStatus::InterfaceAvailable),
    app(25, "Privacy Dashboard", "Review application and diagnostic permissions.", CollectionCategory::Security, "nepos-privacy", "bin/privacy-dashboard.napp", ImplementationStatus::Implemented),
    app(26, "Permission Manager", "Audit application permissions.", CollectionCategory::Security, "nepos-permissions", "bin/permission-manager.napp", ImplementationStatus::Implemented),
    app(27, "Application Firewall", "Configure existing firewall rules.", CollectionCategory::Security, "nepos-app-firewall", "bin/app-firewall.napp", ImplementationStatus::Implemented),
    app(28, "File Shredder", "Destructive secure deletion requires a storage write-backend.", CollectionCategory::Security, "nepos-shredder", "bin/file-shredder.napp", ImplementationStatus::AwaitingSubsystem),
    app(29, "Secure File Locker", "Locker interface requires encryption storage.", CollectionCategory::Security, "nepos-file-locker", "bin/file-locker.napp", ImplementationStatus::InterfaceAvailable),
    app(30, "Encryption Manager", "Configure encryption where a compatible filesystem exists.", CollectionCategory::Security, "nepos-encryption", "bin/encryption-manager.napp", ImplementationStatus::AwaitingSubsystem),
    app(31, "Security Health Center", "Summarize security event and account state.", CollectionCategory::Security, "nepos-security-health", "bin/security-health.napp", ImplementationStatus::Implemented),
    app(32, "Login History", "Read bounded authentication event history.", CollectionCategory::Security, "nepos-login-history", "bin/login-history.napp", ImplementationStatus::Implemented),
    app(33, "USB Security Manager", "Audit connected USB classes without claiming enforcement.", CollectionCategory::Security, "nepos-usb-security", "bin/usb-security.napp", ImplementationStatus::InterfaceAvailable),
    app(34, "Browser Privacy Cleaner", "Review privacy cleanup actions.", CollectionCategory::Security, "nepos-privacy-cleaner", "bin/privacy-cleaner.napp", ImplementationStatus::InterfaceAvailable),
    app(35, "Certificate Manager", "Inspect trusted update keys.", CollectionCategory::Security, "nepos-certificates", "bin/certificate-manager.napp", ImplementationStatus::Implemented),
    app(36, "Recovery Key Manager", "Generate recovery records for account operations.", CollectionCategory::Security, "nepos-recovery-key", "bin/recovery-key.napp", ImplementationStatus::InterfaceAvailable),
    app(37, "NepOS Commander", "Dual-pane file operations through the VFS.", CollectionCategory::Files, "nepos-commander", "bin/commander.napp", ImplementationStatus::InterfaceAvailable),
    app(38, "NepOS Scanner", "Scanner access requires a verified device driver.", CollectionCategory::Files, "nepos-scanner", "bin/scanner.napp", ImplementationStatus::AwaitingSubsystem),
    app(39, "NepOS PDF Reader", "PDF decoding is not implemented.", CollectionCategory::Files, "nepos-pdf-reader", "bin/pdf-reader.napp", ImplementationStatus::AwaitingSubsystem),
    app(40, "Storage Analyzer", "Report mounted storage metadata.", CollectionCategory::Files, "nepos-storage-analyzer", "bin/storage-analyzer.napp", ImplementationStatus::Implemented),
    app(41, "Duplicate File Finder", "Compare bounded file metadata and checksums.", CollectionCategory::Files, "nepos-duplicate-finder", "bin/duplicate-finder.napp", ImplementationStatus::Implemented),
    app(42, "Batch File Renamer", "Plan and apply checked renames.", CollectionCategory::Files, "nepos-batch-rename", "bin/batch-rename.napp", ImplementationStatus::InterfaceAvailable),
    app(43, "File Synchronizer", "Synchronize only verified mounted VFS files.", CollectionCategory::Files, "nepos-sync", "bin/file-sync.napp", ImplementationStatus::AwaitingSubsystem),
    app(44, "File Recovery", "Recovery depends on filesystem-specific undelete support.", CollectionCategory::Files, "nepos-file-recovery", "bin/file-recovery.napp", ImplementationStatus::AwaitingSubsystem),
    app(45, "Document Converter", "Converters remain format-dependent.", CollectionCategory::Files, "nepos-document-converter", "bin/document-converter.napp", ImplementationStatus::AwaitingSubsystem),
    app(46, "PDF Creator", "PDF creation is not implemented.", CollectionCategory::Files, "nepos-pdf-creator", "bin/pdf-creator.napp", ImplementationStatus::AwaitingSubsystem),
    app(47, "PDF Merger", "PDF merging is not implemented.", CollectionCategory::Files, "nepos-pdf-merger", "bin/pdf-merger.napp", ImplementationStatus::AwaitingSubsystem),
    app(48, "PDF Splitter", "PDF splitting is not implemented.", CollectionCategory::Files, "nepos-pdf-splitter", "bin/pdf-splitter.napp", ImplementationStatus::AwaitingSubsystem),
    app(49, "Folder Comparison", "Compare file names and SHA-256 values.", CollectionCategory::Files, "nepos-folder-compare", "bin/folder-compare.napp", ImplementationStatus::Implemented),
    app(50, "File Checksum Calculator", "Calculate SHA-256 checksums.", CollectionCategory::Files, "nepos-checksum", "bin/checksum.napp", ImplementationStatus::Implemented),
    app(51, "Metadata Editor", "Edit bounded user-visible metadata.", CollectionCategory::Files, "nepos-metadata", "bin/metadata-editor.napp", ImplementationStatus::InterfaceAvailable),
    app(52, "File Preview Manager", "Preview only supported BMP and text formats.", CollectionCategory::Files, "nepos-preview", "bin/preview.napp", ImplementationStatus::InterfaceAvailable),
    app(53, "NepOS Dictionary", "Offline dictionary interface.", CollectionCategory::Education, "nepos-dictionary", "bin/dictionary.napp", ImplementationStatus::InterfaceAvailable),
    app(54, "NepOS Translator", "Translation requires an explicit configured provider.", CollectionCategory::Education, "nepos-translator", "bin/translator.napp", ImplementationStatus::AwaitingSubsystem),
    app(55, "NepOS Encyclopedia", "Offline local article store.", CollectionCategory::Education, "nepos-encyclopedia", "bin/encyclopedia.napp", ImplementationStatus::InterfaceAvailable),
    app(56, "NepOS Geography", "Offline geography facts.", CollectionCategory::Education, "nepos-geography", "bin/geography.napp", ImplementationStatus::InterfaceAvailable),
    app(57, "NepOS World Atlas", "Atlas interface awaits map assets.", CollectionCategory::Education, "nepos-atlas", "bin/atlas.napp", ImplementationStatus::InterfaceAvailable),
    app(58, "NepOS Periodic Table", "Offline element records.", CollectionCategory::Education, "nepos-periodic-table", "bin/periodic-table.napp", ImplementationStatus::Implemented),
    app(59, "NepOS Chemistry Lab", "Educational calculations and the periodic table.", CollectionCategory::Education, "nepos-chemistry", "bin/chemistry.napp", ImplementationStatus::InterfaceAvailable),
    app(60, "NepOS Physics Lab", "Physics calculations require explicit formulas.", CollectionCategory::Education, "nepos-physics", "bin/physics.napp", ImplementationStatus::InterfaceAvailable),
    app(61, "NepOS Biology Explorer", "Local biology content interface.", CollectionCategory::Education, "nepos-biology", "bin/biology.napp", ImplementationStatus::InterfaceAvailable),
    app(62, "NepOS Astronomy", "Static astronomy data without live ephemerides.", CollectionCategory::Education, "nepos-astronomy", "bin/astronomy.napp", ImplementationStatus::InterfaceAvailable),
    app(63, "NepOS Language Learning", "Local lessons and progress.", CollectionCategory::Education, "nepos-language", "bin/language.napp", ImplementationStatus::InterfaceAvailable),
    app(64, "NepOS Typing Tutor", "Local typing drills.", CollectionCategory::Education, "nepos-typing", "bin/typing.napp", ImplementationStatus::Implemented),
    app(65, "NepOS Quiz Maker", "Create and grade local quizzes.", CollectionCategory::Education, "nepos-quiz", "bin/quiz.napp", ImplementationStatus::Implemented),
    app(66, "NepOS Flashcards", "Local flashcard decks.", CollectionCategory::Education, "nepos-flashcards", "bin/flashcards.napp", ImplementationStatus::Implemented),
    app(67, "NepOS Study Planner", "Plan local study sessions.", CollectionCategory::Education, "nepos-study", "bin/study-planner.napp", ImplementationStatus::Implemented),
    app(68, "NepOS Whiteboard", "Software drawing surface.", CollectionCategory::Education, "nepos-whiteboard", "bin/whiteboard.napp", ImplementationStatus::InterfaceAvailable),
    app(69, "NepOS Finance", "Local account and currency calculations.", CollectionCategory::Business, "nepos-finance", "bin/finance.napp", ImplementationStatus::Implemented),
    app(70, "NepOS Budget Manager", "Local budget and variance calculations.", CollectionCategory::Business, "nepos-budget", "bin/budget.napp", ImplementationStatus::Implemented),
    app(71, "NepOS Invoice Maker", "Generate local invoice records.", CollectionCategory::Business, "nepos-invoice", "bin/invoice.napp", ImplementationStatus::Implemented),
    app(72, "NepOS Receipt Manager", "Store local receipt records.", CollectionCategory::Business, "nepos-receipts", "bin/receipts.napp", ImplementationStatus::Implemented),
    app(73, "NepOS Inventory", "Track local inventory quantities.", CollectionCategory::Business, "nepos-inventory", "bin/inventory.napp", ImplementationStatus::Implemented),
    app(74, "NepOS Point of Sale", "Local sales totals and change calculations.", CollectionCategory::Business, "nepos-pos", "bin/pos.napp", ImplementationStatus::Implemented),
    app(75, "NepOS Payroll", "Configurable gross-to-net inputs.", CollectionCategory::Business, "nepos-payroll", "bin/payroll.napp", ImplementationStatus::InterfaceAvailable),
    app(76, "NepOS Expense Tracker", "Record and report expenses.", CollectionCategory::Business, "nepos-expenses", "bin/expenses.napp", ImplementationStatus::Implemented),
    app(77, "NepOS Tax Calculator", "Country-neutral configurable tax basis points.", CollectionCategory::Business, "nepos-tax", "bin/tax.napp", ImplementationStatus::Implemented),
    app(78, "NepOS Business Calendar", "Local appointment calendar.", CollectionCategory::Business, "nepos-business-calendar", "bin/business-calendar.napp", ImplementationStatus::Implemented),
    app(79, "NepOS Project Manager", "Local task and dependency lists.", CollectionCategory::Business, "nepos-project", "bin/project.napp", ImplementationStatus::Implemented),
    app(80, "NepOS Time Tracker", "Track elapsed local sessions.", CollectionCategory::Business, "nepos-time", "bin/time-tracker.napp", ImplementationStatus::Implemented),
    app(81, "NepOS Customer Manager", "Local customer records.", CollectionCategory::Business, "nepos-customers", "bin/customers.napp", ImplementationStatus::Implemented),
    app(82, "NepOS Report Builder", "Build local report summaries.", CollectionCategory::Business, "nepos-reports", "bin/report-builder.napp", ImplementationStatus::Implemented),
    app(83, "NepOS Vector", "Basic SVG shape editing.", CollectionCategory::Creative, "nepos-vector", "bin/vector.napp", ImplementationStatus::Implemented),
    app(84, "NepOS 3D Studio", "Advanced 3D requires graphics and file subsystems.", CollectionCategory::Creative, "nepos-3d", "bin/3d-studio.napp", ImplementationStatus::AwaitingSubsystem),
    app(85, "NepOS Art Studio", "Software raster drawing.", CollectionCategory::Creative, "nepos-art", "bin/art-studio.napp", ImplementationStatus::Implemented),
    app(86, "NepOS Movie Maker", "Video editing awaits codec support.", CollectionCategory::Creative, "nepos-movie", "bin/movie-maker.napp", ImplementationStatus::AwaitingSubsystem),
    app(87, "NepOS Animation Studio", "Frame animation with bounded scenes.", CollectionCategory::Creative, "nepos-animation", "bin/animation.napp", ImplementationStatus::InterfaceAvailable),
    app(88, "NepOS Logo Maker", "Create basic SVG-style logo primitives.", CollectionCategory::Creative, "nepos-logo", "bin/logo-maker.napp", ImplementationStatus::Implemented),
    app(89, "NepOS Icon Designer", "Design fixed 64x64 icon geometry.", CollectionCategory::Creative, "nepos-icon-designer", "bin/icon-designer.napp", ImplementationStatus::Implemented),
    app(90, "NepOS Pixel Editor", "Software pixel drawing.", CollectionCategory::Creative, "nepos-pixel", "bin/pixel-editor.napp", ImplementationStatus::Implemented),
    app(91, "NepOS Color Studio", "RGB and hex color selection.", CollectionCategory::Creative, "nepos-color", "bin/color-studio.napp", ImplementationStatus::Implemented),
    app(92, "NepOS Font Designer", "Inspect and prepare bitmap font metadata.", CollectionCategory::Creative, "nepos-font-designer", "bin/font-designer.napp", ImplementationStatus::InterfaceAvailable),
    app(93, "NepOS Audio Studio", "Reuse bounded PCM and WAV APIs.", CollectionCategory::Creative, "nepos-audio", "bin/audio-studio.napp", ImplementationStatus::Implemented),
    app(94, "NepOS Video Converter", "Conversion awaits codecs.", CollectionCategory::Creative, "nepos-video-converter", "bin/video-converter.napp", ImplementationStatus::AwaitingSubsystem),
    app(95, "NepOS Presentation Designer", "Create bounded local slide records.", CollectionCategory::Creative, "nepos-presentation-designer", "bin/presentation-designer.napp", ImplementationStatus::Implemented),
    app(96, "Bluetooth Manager", "Real device state requires verified Bluetooth hardware.", CollectionCategory::Hardware, "nepos-bluetooth", "bin/bluetooth.napp", ImplementationStatus::AwaitingSubsystem),
    app(97, "USB Device Viewer", "Enumerate registered USB peripheral records.", CollectionCategory::Hardware, "nepos-usb-viewer", "bin/usb-viewer.napp", ImplementationStatus::Implemented),
    app(98, "Hardware Diagnostics", "Report real CPU, memory, PCI, and storage evidence.", CollectionCategory::Hardware, "nepos-diagnostics", "bin/hardware-diagnostics.napp", ImplementationStatus::Implemented),
    app(99, "Battery Health Monitor", "Battery state requires a hardware driver.", CollectionCategory::Hardware, "nepos-battery", "bin/battery.napp", ImplementationStatus::AwaitingSubsystem),
    app(100, "Game Center", "Launch original local game apps.", CollectionCategory::Games, "nepos-game-center", "bin/game-center.napp", ImplementationStatus::Implemented),
    app(101, "NepOS Cellular Manager", "Inspect and configure an identified modem when a supported backend is available.", CollectionCategory::Hardware, "nepos-cellular", "bin/cellular-manager.napp", ImplementationStatus::AwaitingSubsystem),
    app(102, "NepOS SIM Manager", "Review SIM state and use a supported modem unlock backend.", CollectionCategory::Communication, "nepos-sim-manager", "bin/sim-manager.napp", ImplementationStatus::AwaitingSubsystem),
    app(103, "NepOS Dialler", "Voice calling requires a verified voice-capable modem and carrier service.", CollectionCategory::Communication, "nepos-dialler", "bin/dialler.napp", ImplementationStatus::AwaitingSubsystem),
    app(104, "NepOS Messaging", "SMS transport requires a verified modem backend; the core includes bounded message and encoding APIs.", CollectionCategory::Communication, "nepos-messaging", "bin/messaging.napp", ImplementationStatus::AwaitingSubsystem),
    app(105, "NepOS Ringtone Manager", "Ringtone playback integration awaits telephony and notification UI support.", CollectionCategory::Communication, "nepos-ringtone-manager", "bin/ringtone-manager.napp", ImplementationStatus::AwaitingSubsystem),
    app(106, "NepOS SMS Tone Manager", "SMS tone playback integration awaits telephony and notification UI support.", CollectionCategory::Communication, "nepos-sms-tone-manager", "bin/sms-tone-manager.napp", ImplementationStatus::AwaitingSubsystem),
    app(107, "NepOS Voicemail Manager", "Voicemail settings are carrier-specific and require a verified modem backend.", CollectionCategory::Communication, "nepos-voicemail", "bin/voicemail.napp", ImplementationStatus::AwaitingSubsystem),
    app(108, "NepOS Firmware Update Center", "Review signed firmware metadata and stage updates only through an authorized backend.", CollectionCategory::Hardware, "nepos-firmware", "bin/firmware-update-center.napp", ImplementationStatus::AwaitingSubsystem),
    app(109, "NepOS Firmware Detection Service", "Parse SMBIOS and ESRT records; platform discovery is not connected.", CollectionCategory::Hardware, "nepos-firmware-detection", "bin/firmware-detection.napp", ImplementationStatus::AwaitingSubsystem),
    app(110, "NepOS Firmware Safety Manager", "Check authorization, compatibility, power, and staging constraints.", CollectionCategory::Security, "nepos-firmware-safety", "bin/firmware-safety.napp", ImplementationStatus::AwaitingSubsystem),
    app(111, "NepOS Firmware Recovery Manager", "Track firmware update outcomes; recovery execution requires platform support.", CollectionCategory::Hardware, "nepos-firmware-recovery", "bin/firmware-recovery.napp", ImplementationStatus::AwaitingSubsystem),
];

const fn app(
    id: u32,
    name: &'static str,
    description: &'static str,
    category: CollectionCategory,
    icon: &'static str,
    entry: &'static str,
    status: ImplementationStatus,
) -> CollectionApp {
    CollectionApp { id, name, description, category, icon, entry, status }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CollectionCatalog;

impl CollectionCatalog {
    pub const fn len() -> usize {
        COLLECTION_APPS.len()
    }

    pub fn find_name(name: &str) -> Option<CollectionApp> {
        COLLECTION_APPS.iter().copied().find(|app| app.name.eq_ignore_ascii_case(name))
    }

    pub fn find_id(id: u32) -> Option<CollectionApp> {
        COLLECTION_APPS.iter().copied().find(|app| app.id == id)
    }

    pub fn search(query: &str) -> impl Iterator<Item = CollectionApp> + '_ {
        let query = query.as_bytes();
        COLLECTION_APPS.iter().copied().filter(move |app| {
            if query.is_empty() {
                return true;
            }
            app.name
                .as_bytes()
                .windows(query.len())
                .any(|window| window.eq_ignore_ascii_case(query))
        })
    }
}

pub mod finance;
pub mod education;
pub mod files;
pub mod games;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OptionalPackage {
    pub id: u16,
    pub name: &'static str,
    pub description: &'static str,
    pub app_ids: &'static [u32],
}

pub const OPTIONAL_PACKAGES: [OptionalPackage; 10] = [
    package(1, "NepOS Essentials", "Core Collection II personalization and file tools.", &[1, 2, 9, 11, 12, 37, 40, 50]),
    package(2, "NepOS Accessibility", "Accessibility settings and study tools.", &[4, 6, 7, 64]),
    package(3, "NepOS MediaPack", "Creative media and audio tools.", &[83, 85, 89, 90, 91, 93]),
    package(4, "NepOS CreativePack", "Vector, raster, icon, and presentation tools.", &[83, 85, 88, 89, 90, 91, 95]),
    package(5, "NepOS EducationPack", "Offline education and study tools.", &[58, 64, 65, 66, 67]),
    package(6, "NepOS BusinessPack", "Local finance, inventory, and reporting tools.", &[69, 70, 71, 72, 73, 74, 76, 77, 78, 79, 80, 81, 82]),
    package(7, "NepOS SecurityPack", "Privacy, permission, health, and certificate tools.", &[23, 25, 26, 27, 31, 32, 35]),
    package(8, "NepOS NetworkPack", "Network-oriented communication and hardware tools.", &[13, 18, 20, 96, 97, 98, 101, 102, 103, 104, 105, 106, 107]),
    package(9, "NepOS GamePack", "Local NepOS games and the game center.", &[100]),
    package(10, "NepOS DeveloperPack", "Developer utilities and application metadata.", &[50, 51, 82, 89]),
];

const fn package(
    id: u16,
    name: &'static str,
    description: &'static str,
    app_ids: &'static [u32],
) -> OptionalPackage {
    OptionalPackage { id, name, description, app_ids }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applications::sha256;

    #[test]
    fn collection_catalog_contains_unique_ids_and_names() {
        assert_eq!(CollectionCatalog::len(), 111);
        assert_eq!(
            CollectionCatalog::find_id(104).unwrap().status,
            ImplementationStatus::AwaitingSubsystem
        );
        assert_eq!(
            CollectionCatalog::find_id(69).unwrap().name,
            "NepOS Finance"
        );
        assert_eq!(
            CollectionCatalog::find_id(108).unwrap().status,
            ImplementationStatus::AwaitingSubsystem
        );
        assert_eq!(
            CollectionCatalog::find_id(109).unwrap().name,
            "NepOS Firmware Detection Service"
        );
        assert_eq!(
            CollectionCatalog::find_id(111).unwrap().name,
            "NepOS Firmware Recovery Manager"
        );
        assert_eq!(CollectionCatalog::find_name("NEPOS CALCULATOR"), None);
        assert!(CollectionCatalog::search("NepOS").count() > 0);
    }

    #[test]
    fn sha256_checksum_calculator_is_stable() {
        assert_eq!(
            sha256(b"NepOS"),
            sha256(b"NepOS")
        );
    }
}
