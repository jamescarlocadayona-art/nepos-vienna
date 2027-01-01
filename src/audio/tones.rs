use crate::cellular::CellularManager;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToneKind {
    IncomingCall,
    SmsMessage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToneId {
    kind: ToneKind,
    index: u8,
}

impl ToneId {
    pub const fn kind(self) -> ToneKind {
        self.kind
    }

    pub const fn index(self) -> u8 {
        self.index
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToneAsset {
    pub id: ToneId,
    pub name: &'static str,
    pub path: &'static str,
    pub kind: ToneKind,
    pub requires_cellular: bool,
}

const fn tone(
    kind: ToneKind,
    index: u8,
    name: &'static str,
    path: &'static str,
    requires_cellular: bool,
) -> ToneAsset {
    ToneAsset {
        id: ToneId { kind, index },
        name,
        path,
        kind,
        requires_cellular,
    }
}

pub const RINGTONES: [ToneAsset; 25] = [
    tone(
        ToneKind::IncomingCall,
        0,
        "Always here",
        "assets/ringtone/Always here.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        1,
        "Chipper",
        "assets/ringtone/Chipper.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        2,
        "Delirium",
        "assets/ringtone/Delirium.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        3,
        "Euphoria",
        "assets/ringtone/Euphoria.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        4,
        "Glint",
        "assets/ringtone/Glint.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        5,
        "Higher",
        "assets/ringtone/Higher.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        6,
        "Incoming",
        "assets/ringtone/Incoming.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        7,
        "Low band",
        "assets/ringtone/Low band.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        8,
        "Low",
        "assets/ringtone/Low.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        9,
        "Marbles",
        "assets/ringtone/Marbles.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        10,
        "Night hype",
        "assets/ringtone/Night hype.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        11,
        "Nostalgia",
        "assets/ringtone/Nostalgia.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        12,
        "Nuance",
        "assets/ringtone/Nuance.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        13,
        "Past times",
        "assets/ringtone/Past times.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        14,
        "Peal",
        "assets/ringtone/Peal.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        15,
        "Polaris",
        "assets/ringtone/Polaris.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        16,
        "Re-treat",
        "assets/ringtone/Re-treat.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        17,
        "Ring ring",
        "assets/ringtone/Ring ring.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        18,
        "Shine",
        "assets/ringtone/Shine.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        19,
        "Signum",
        "assets/ringtone/Signum.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        20,
        "Soulful",
        "assets/ringtone/Soulful.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        21,
        "Stinger",
        "assets/ringtone/Stinger.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        22,
        "Sunsilk",
        "assets/ringtone/Sunsilk.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        23,
        "Sweet jamming",
        "assets/ringtone/Sweet jamming.aac",
        false,
    ),
    tone(
        ToneKind::IncomingCall,
        24,
        "The trick",
        "assets/ringtone/The trick.aac",
        false,
    ),
];

pub const MESSAGE_TONES: [ToneAsset; 6] = [
    tone(
        ToneKind::SmsMessage,
        0,
        "Message 1",
        "assets/msg_tone/Message 1.aac",
        false,
    ),
    tone(
        ToneKind::SmsMessage,
        1,
        "Message 2",
        "assets/msg_tone/Message 2.aac",
        false,
    ),
    tone(
        ToneKind::SmsMessage,
        2,
        "Message 3",
        "assets/msg_tone/Message 3.aac",
        false,
    ),
    tone(
        ToneKind::SmsMessage,
        3,
        "Message 4",
        "assets/msg_tone/Message 4.aac",
        false,
    ),
    tone(
        ToneKind::SmsMessage,
        4,
        "Message 5",
        "assets/msg_tone/Message 5.aac",
        false,
    ),
    tone(
        ToneKind::SmsMessage,
        5,
        "Message 6",
        "assets/msg_tone/Message 6.aac",
        false,
    ),
];

pub const fn asset_manifest() -> &'static str {
    include_str!("../../assets/audio-tones.json")
}

pub fn available_ringtones<const MODEMS: usize>(
    cellular: &CellularManager<MODEMS>,
) -> impl Iterator<Item = ToneAsset> + '_ {
    RINGTONES
        .iter()
        .copied()
        .filter(move |asset| is_available(*asset, cellular.has_voice_capable_modem()))
}

pub fn available_message_tones<const MODEMS: usize>(
    cellular: &CellularManager<MODEMS>,
) -> impl Iterator<Item = ToneAsset> + '_ {
    MESSAGE_TONES
        .iter()
        .copied()
        .filter(move |_| cellular.has_sms_capable_modem())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToneError {
    NotFound,
    WrongKind,
    CellularUnavailable,
    CapacityReached,
    InvalidIdentifier,
    InvalidVolume,
}

#[derive(Clone, Copy)]
struct SimToneSelection {
    sim_id: u8,
    ringtone: Option<ToneId>,
    message_tone: Option<ToneId>,
}

#[derive(Clone, Copy)]
struct ContactToneSelection {
    contact_id: u32,
    ringtone: ToneId,
}

pub struct TonePreferences<const SIMS: usize, const CONTACTS: usize> {
    default_ringtone: Option<ToneId>,
    default_message_tone: Option<ToneId>,
    sims: [Option<SimToneSelection>; SIMS],
    contacts: [Option<ContactToneSelection>; CONTACTS],
    volume: u8,
    silent: bool,
    do_not_disturb: bool,
}

impl<const SIMS: usize, const CONTACTS: usize> TonePreferences<SIMS, CONTACTS> {
    pub const fn new() -> Self {
        Self {
            default_ringtone: None,
            default_message_tone: None,
            sims: [None; SIMS],
            contacts: [None; CONTACTS],
            volume: 70,
            silent: false,
            do_not_disturb: false,
        }
    }

    pub fn set_default_ringtone<const MODEMS: usize>(
        &mut self,
        id: ToneId,
        cellular: &CellularManager<MODEMS>,
    ) -> Result<(), ToneError> {
        validate_tone(
            id,
            ToneKind::IncomingCall,
            cellular.has_voice_capable_modem(),
        )?;
        self.default_ringtone = Some(id);
        Ok(())
    }

    pub fn set_default_message_tone<const MODEMS: usize>(
        &mut self,
        id: ToneId,
        cellular: &CellularManager<MODEMS>,
    ) -> Result<(), ToneError> {
        validate_tone(id, ToneKind::SmsMessage, cellular.has_sms_capable_modem())?;
        self.default_message_tone = Some(id);
        Ok(())
    }

    pub fn set_sim_ringtone<const MODEMS: usize>(
        &mut self,
        sim_id: u8,
        id: ToneId,
        cellular: &CellularManager<MODEMS>,
    ) -> Result<(), ToneError> {
        if !cellular.has_voice_capable_modem() {
            return Err(ToneError::CellularUnavailable);
        }
        validate_tone(
            id,
            ToneKind::IncomingCall,
            cellular.has_voice_capable_modem(),
        )?;
        self.sim_slot(sim_id)?.ringtone = Some(id);
        Ok(())
    }

    pub fn set_sim_message_tone<const MODEMS: usize>(
        &mut self,
        sim_id: u8,
        id: ToneId,
        cellular: &CellularManager<MODEMS>,
    ) -> Result<(), ToneError> {
        validate_tone(id, ToneKind::SmsMessage, cellular.has_sms_capable_modem())?;
        self.sim_slot(sim_id)?.message_tone = Some(id);
        Ok(())
    }

    pub fn set_contact_ringtone<const MODEMS: usize>(
        &mut self,
        contact_id: u32,
        id: ToneId,
        cellular: &CellularManager<MODEMS>,
    ) -> Result<(), ToneError> {
        if contact_id == 0 {
            return Err(ToneError::InvalidIdentifier);
        }
        if !cellular.has_voice_capable_modem() {
            return Err(ToneError::CellularUnavailable);
        }
        validate_tone(
            id,
            ToneKind::IncomingCall,
            cellular.has_voice_capable_modem(),
        )?;
        if let Some(selection) = self
            .contacts
            .iter_mut()
            .flatten()
            .find(|entry| entry.contact_id == contact_id)
        {
            selection.ringtone = id;
            return Ok(());
        }
        let selection = self
            .contacts
            .iter_mut()
            .find(|entry| entry.is_none())
            .ok_or(ToneError::CapacityReached)?;
        *selection = Some(ContactToneSelection {
            contact_id,
            ringtone: id,
        });
        Ok(())
    }

    pub fn set_silent(&mut self, silent: bool) {
        self.silent = silent;
    }

    pub fn set_do_not_disturb(&mut self, enabled: bool) {
        self.do_not_disturb = enabled;
    }

    pub fn set_volume(&mut self, volume: u8) -> Result<(), ToneError> {
        if volume > 100 {
            return Err(ToneError::InvalidVolume);
        }
        self.volume = volume;
        Ok(())
    }

    pub const fn volume(&self) -> u8 {
        self.volume
    }

    pub const fn silent(&self) -> bool {
        self.silent
    }

    pub const fn do_not_disturb(&self) -> bool {
        self.do_not_disturb
    }

    pub fn selected_ringtone<const MODEMS: usize>(
        &self,
        sim_id: u8,
        contact_id: Option<u32>,
        cellular: &CellularManager<MODEMS>,
    ) -> Option<ToneAsset> {
        if self.silent || self.do_not_disturb || !cellular.has_voice_capable_modem() {
            return None;
        }
        let contact_tone = contact_id.and_then(|contact_id| {
            self.contacts
                .iter()
                .flatten()
                .find(|entry| entry.contact_id == contact_id)
                .map(|entry| entry.ringtone)
        });
        let sim_tone = self
            .sims
            .iter()
            .flatten()
            .find(|entry| entry.sim_id == sim_id)
            .and_then(|entry| entry.ringtone);
        find_tone(contact_tone.or(sim_tone).or(self.default_ringtone)?)
    }

    pub fn selected_message_tone<const MODEMS: usize>(
        &self,
        sim_id: u8,
        cellular: &CellularManager<MODEMS>,
    ) -> Option<ToneAsset> {
        if self.silent || self.do_not_disturb || !cellular.has_sms_capable_modem() {
            return None;
        }
        let sim_tone = self
            .sims
            .iter()
            .flatten()
            .find(|entry| entry.sim_id == sim_id)
            .and_then(|entry| entry.message_tone);
        find_tone(sim_tone.or(self.default_message_tone)?)
    }

    fn sim_slot(&mut self, sim_id: u8) -> Result<&mut SimToneSelection, ToneError> {
        if sim_id == 0 {
            return Err(ToneError::InvalidIdentifier);
        }
        if let Some(index) = self
            .sims
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.sim_id == sim_id))
        {
            return self.sims[index].as_mut().ok_or(ToneError::CapacityReached);
        }
        let slot = self
            .sims
            .iter_mut()
            .find(|entry| entry.is_none())
            .ok_or(ToneError::CapacityReached)?;
        *slot = Some(SimToneSelection {
            sim_id,
            ringtone: None,
            message_tone: None,
        });
        slot.as_mut().ok_or(ToneError::CapacityReached)
    }
}

impl<const SIMS: usize, const CONTACTS: usize> Default for TonePreferences<SIMS, CONTACTS> {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_tone(
    id: ToneId,
    expected: ToneKind,
    cellular_capability: bool,
) -> Result<ToneAsset, ToneError> {
    if id.kind != expected {
        return Err(ToneError::WrongKind);
    }
    let asset = find_tone(id).ok_or(ToneError::NotFound)?;
    if (asset.requires_cellular || expected == ToneKind::SmsMessage) && !cellular_capability {
        return Err(ToneError::CellularUnavailable);
    }
    Ok(asset)
}

fn find_tone(id: ToneId) -> Option<ToneAsset> {
    match id.kind {
        ToneKind::IncomingCall => RINGTONES.get(id.index as usize).copied(),
        ToneKind::SmsMessage => MESSAGE_TONES.get(id.index as usize).copied(),
    }
}

fn is_available(asset: ToneAsset, cellular_capability: bool) -> bool {
    !asset.requires_cellular || cellular_capability
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cellular::{ModemDescriptor, ModemTransport};

    fn cellular_manager(voice: bool, sms: bool) -> CellularManager<1> {
        let mut manager = CellularManager::new();
        if voice || sms {
            manager
                .register_detected(ModemDescriptor {
                    id: 1,
                    vendor_id: 0x1234,
                    product_id: 0x5678,
                    transport: ModemTransport::AtCommand,
                    voice_supported: voice,
                    sms_supported: sms,
                })
                .unwrap();
        }
        manager
    }

    #[test]
    fn only_present_tones_are_registered_and_nokia_tune_is_absent() {
        let no_cellular = cellular_manager(false, false);
        assert_eq!(available_ringtones(&no_cellular).count(), 25);
        assert_eq!(available_message_tones(&no_cellular).count(), 0);
        assert!(!RINGTONES.iter().any(|tone| tone.name == "Nokia Tune"));
    }

    #[test]
    fn cellular_tone_preferences_are_capability_checked_and_overridable() {
        let no_cellular = cellular_manager(false, false);
        let ringtone = RINGTONES[0].id;
        let message = MESSAGE_TONES[1].id;
        let mut preferences = TonePreferences::<2, 2>::new();
        let cellular = cellular_manager(true, true);
        assert_eq!(preferences.selected_ringtone(1, None, &cellular), None);
        preferences
            .set_default_ringtone(ringtone, &no_cellular)
            .unwrap();
        assert_eq!(
            preferences.set_sim_ringtone(1, ringtone, &no_cellular),
            Err(ToneError::CellularUnavailable)
        );
        assert_eq!(
            preferences.set_contact_ringtone(42, ringtone, &no_cellular),
            Err(ToneError::CellularUnavailable)
        );
        assert_eq!(
            preferences.set_default_message_tone(message, &no_cellular),
            Err(ToneError::CellularUnavailable)
        );

        assert_eq!(
            available_message_tones(&cellular).count(),
            MESSAGE_TONES.len()
        );
        preferences
            .set_default_ringtone(ringtone, &cellular)
            .unwrap();
        preferences
            .set_default_message_tone(message, &cellular)
            .unwrap();
        preferences
            .set_sim_ringtone(1, RINGTONES[1].id, &cellular)
            .unwrap();
        preferences
            .set_contact_ringtone(42, RINGTONES[2].id, &cellular)
            .unwrap();

        assert_eq!(
            preferences.selected_ringtone(1, Some(42), &cellular),
            Some(RINGTONES[2])
        );
        assert_eq!(
            preferences.selected_ringtone(1, None, &cellular),
            Some(RINGTONES[1])
        );
        assert_eq!(
            preferences.selected_message_tone(1, &cellular),
            Some(MESSAGE_TONES[1])
        );
        preferences.set_do_not_disturb(true);
        assert_eq!(preferences.selected_ringtone(1, None, &cellular), None);
        assert_eq!(preferences.selected_message_tone(1, &cellular), None);
        preferences.set_do_not_disturb(false);
        preferences.set_silent(true);
        assert_eq!(preferences.selected_ringtone(1, None, &cellular), None);
        assert_eq!(preferences.selected_message_tone(1, &cellular), None);
    }

    #[test]
    fn cellular_only_tones_are_hidden_without_capability_and_volume_is_bounded() {
        let cellular_only = tone(
            ToneKind::IncomingCall,
            0,
            "Carrier tone",
            "assets/ringtone/carrier.aac",
            true,
        );
        assert!(!is_available(cellular_only, false));
        assert!(is_available(cellular_only, true));

        let mut preferences = TonePreferences::<0, 0>::new();
        assert_eq!(preferences.set_volume(101), Err(ToneError::InvalidVolume));
        preferences.set_silent(true);
        assert!(preferences.silent());
        assert_eq!(preferences.volume(), 70);
    }

    #[test]
    fn tone_manifest_matches_the_registered_catalog_and_has_unknown_rights() {
        let manifest = asset_manifest();
        assert_eq!(manifest.matches("\"path\"").count(), 31);
        assert!(manifest.contains("\"cellularOnlyTones\": []"));
        assert!(manifest.contains("Nokia Tune.aac is not present"));
        assert!(manifest.contains("\"rightsStatus\":\"unknown\""));
        assert!(manifest.contains("\"packaged\":false"));
        for asset in RINGTONES.iter().chain(MESSAGE_TONES.iter()) {
            assert!(manifest.contains(asset.path));
        }
    }
}
