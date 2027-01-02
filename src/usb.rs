use crate::devices::StorageInfo;

pub const MAX_USB_DESCRIPTOR_BYTES: usize = 4096;
pub const MAX_USB_TRANSFER_BYTES: usize = 64 * 1024;
pub const BOT_CBW_LENGTH: usize = 31;
pub const BOT_CSW_LENGTH: usize = 13;
pub const SCSI_CDB_LENGTH: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UsbError {
    TruncatedDescriptor,
    InvalidDescriptor,
    DescriptorTooLarge,
    MassStorageInterfaceNotFound,
    MissingBulkEndpoint,
    InvalidEndpoint,
    InvalidTransferLength,
    InvalidLba,
    InvalidBotState,
    InvalidCbw,
    InvalidCsw,
    CommandFailed,
    PhaseError,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsbDeviceDescriptor {
    pub usb_version: u16,
    pub device_class: u8,
    pub device_subclass: u8,
    pub protocol: u8,
    pub max_packet_size_zero: u8,
    pub vendor_id: u16,
    pub product_id: u16,
    pub device_version: u16,
    pub configurations: u8,
}

impl UsbDeviceDescriptor {
    pub fn parse(bytes: &[u8]) -> Result<Self, UsbError> {
        if bytes.len() < 18 {
            return Err(UsbError::TruncatedDescriptor);
        }
        if bytes[0] != 18 || bytes[1] != 1 {
            return Err(UsbError::InvalidDescriptor);
        }
        Ok(Self {
            usb_version: u16::from_le_bytes([bytes[2], bytes[3]]),
            device_class: bytes[4],
            device_subclass: bytes[5],
            protocol: bytes[6],
            max_packet_size_zero: bytes[7],
            vendor_id: u16::from_le_bytes([bytes[8], bytes[9]]),
            product_id: u16::from_le_bytes([bytes[10], bytes[11]]),
            device_version: u16::from_le_bytes([bytes[12], bytes[13]]),
            configurations: bytes[17],
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MassStorageEndpoints {
    pub configuration_value: u8,
    pub interface_number: u8,
    pub interface_alternate: u8,
    pub bulk_in_address: u8,
    pub bulk_out_address: u8,
    pub bulk_in_max_packet: u16,
    pub bulk_out_max_packet: u16,
}

pub fn parse_mass_storage_endpoints(bytes: &[u8]) -> Result<MassStorageEndpoints, UsbError> {
    if bytes.len() > MAX_USB_DESCRIPTOR_BYTES {
        return Err(UsbError::DescriptorTooLarge);
    }
    if bytes.len() < 9 || bytes[0] != 9 || bytes[1] != 2 {
        return Err(UsbError::InvalidDescriptor);
    }
    let total_length = u16::from_le_bytes([bytes[2], bytes[3]]) as usize;
    if total_length < 9 || total_length > bytes.len() || total_length > MAX_USB_DESCRIPTOR_BYTES {
        return Err(UsbError::TruncatedDescriptor);
    }
    let configuration_value = bytes[5];
    let mut offset = 0usize;
    let mut selected_interface = None;
    let mut bulk_in = None;
    let mut bulk_out = None;
    while offset < total_length {
        if total_length - offset < 2 {
            return Err(UsbError::TruncatedDescriptor);
        }
        let length = bytes[offset] as usize;
        let kind = bytes[offset + 1];
        if length < 2
            || offset
                .checked_add(length)
                .is_none_or(|end| end > total_length)
        {
            return Err(UsbError::InvalidDescriptor);
        }
        let descriptor = &bytes[offset..offset + length];
        match kind {
            4 => {
                if length < 9 {
                    return Err(UsbError::InvalidDescriptor);
                }
                let mass_storage =
                    descriptor[5] == 0x08 && descriptor[6] == 0x06 && descriptor[7] == 0x50;
                selected_interface = mass_storage.then_some((descriptor[2], descriptor[3]));
                bulk_in = None;
                bulk_out = None;
            }
            5 if selected_interface.is_some() => {
                if length < 7 {
                    return Err(UsbError::InvalidDescriptor);
                }
                let address = descriptor[2];
                let attributes = descriptor[3] & 0x03;
                let packet_size = u16::from_le_bytes([descriptor[4], descriptor[5]]) & 0x07ff;
                if address & 0x0f == 0 || address & 0x70 != 0 || packet_size == 0 {
                    return Err(UsbError::InvalidEndpoint);
                }
                if packet_size > 1024 {
                    return Err(UsbError::InvalidEndpoint);
                }
                if attributes == 2 {
                    if address & 0x80 != 0 {
                        bulk_in = Some((address, packet_size));
                    } else {
                        bulk_out = Some((address, packet_size));
                    }
                }
            }
            _ => {}
        }
        if selected_interface.is_some() && bulk_in.is_some() && bulk_out.is_some() {
            let (interface_number, interface_alternate) = selected_interface.unwrap();
            let (bulk_in_address, bulk_in_max_packet) = bulk_in.unwrap();
            let (bulk_out_address, bulk_out_max_packet) = bulk_out.unwrap();
            return Ok(MassStorageEndpoints {
                configuration_value,
                interface_number,
                interface_alternate,
                bulk_in_address,
                bulk_out_address,
                bulk_in_max_packet,
                bulk_out_max_packet,
            });
        }
        offset += length;
    }
    Err(UsbError::MassStorageInterfaceNotFound)
}

pub fn validate_transfer(info: StorageInfo, lba: u64, length: usize) -> Result<u16, UsbError> {
    if info.block_size == 0
        || length == 0
        || length > MAX_USB_TRANSFER_BYTES
        || length % info.block_size as usize != 0
    {
        return Err(UsbError::InvalidTransferLength);
    }
    let blocks = length / info.block_size as usize;
    let blocks = u16::try_from(blocks).map_err(|_| UsbError::InvalidTransferLength)?;
    let end = lba
        .checked_add(u64::from(blocks))
        .ok_or(UsbError::InvalidLba)?;
    if lba >= info.block_count || end > info.block_count || end - 1 > u32::MAX as u64 {
        return Err(UsbError::InvalidLba);
    }
    Ok(blocks)
}

pub fn scsi_inquiry(cdb: &mut [u8; SCSI_CDB_LENGTH], allocation_length: u8) {
    *cdb = [0; SCSI_CDB_LENGTH];
    cdb[0] = 0x12;
    cdb[4] = allocation_length;
}

pub fn scsi_test_unit_ready(cdb: &mut [u8; SCSI_CDB_LENGTH]) {
    *cdb = [0; SCSI_CDB_LENGTH];
}

pub fn scsi_read_capacity_10(cdb: &mut [u8; SCSI_CDB_LENGTH]) {
    *cdb = [0; SCSI_CDB_LENGTH];
    cdb[0] = 0x25;
}

pub fn scsi_read_10(
    cdb: &mut [u8; SCSI_CDB_LENGTH],
    lba: u64,
    blocks: u16,
) -> Result<(), UsbError> {
    if lba > u32::MAX as u64 || blocks == 0 {
        return Err(UsbError::InvalidLba);
    }
    *cdb = [0; SCSI_CDB_LENGTH];
    cdb[0] = 0x28;
    cdb[2..6].copy_from_slice(&(lba as u32).to_be_bytes());
    cdb[7..9].copy_from_slice(&blocks.to_be_bytes());
    Ok(())
}

pub fn scsi_write_10(
    cdb: &mut [u8; SCSI_CDB_LENGTH],
    lba: u64,
    blocks: u16,
) -> Result<(), UsbError> {
    scsi_read_10(cdb, lba, blocks)?;
    cdb[0] = 0x2a;
    Ok(())
}

pub fn scsi_synchronize_cache_10(cdb: &mut [u8; SCSI_CDB_LENGTH]) {
    *cdb = [0; SCSI_CDB_LENGTH];
    cdb[0] = 0x35;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandBlockWrapper {
    pub tag: u32,
    pub transfer_length: u32,
    pub direction_in: bool,
    pub lun: u8,
    pub cdb: [u8; SCSI_CDB_LENGTH],
    pub cdb_length: u8,
}

impl CommandBlockWrapper {
    pub fn encode(self, output: &mut [u8; BOT_CBW_LENGTH]) -> Result<(), UsbError> {
        if self.tag == 0
            || self.cdb_length == 0
            || self.cdb_length as usize > SCSI_CDB_LENGTH
            || self.lun > 0x0f
        {
            return Err(UsbError::InvalidCbw);
        }
        output.fill(0);
        output[0..4].copy_from_slice(&0x4342_5355u32.to_le_bytes());
        output[4..8].copy_from_slice(&self.tag.to_le_bytes());
        output[8..12].copy_from_slice(&self.transfer_length.to_le_bytes());
        output[12] = if self.direction_in { 0x80 } else { 0 };
        output[13] = self.lun;
        output[14] = self.cdb_length;
        output[15..31].copy_from_slice(&self.cdb);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandStatusWrapper {
    pub tag: u32,
    pub residue: u32,
    pub status: u8,
}

impl CommandStatusWrapper {
    pub fn parse(bytes: &[u8], expected_tag: u32) -> Result<Self, UsbError> {
        if bytes.len() != BOT_CSW_LENGTH
            || u32::from_le_bytes(bytes[0..4].try_into().unwrap()) != 0x5342_5355
        {
            return Err(UsbError::InvalidCsw);
        }
        let tag = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let residue = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let status = bytes[12];
        if tag != expected_tag || status > 2 {
            return Err(UsbError::InvalidCsw);
        }
        if status == 2 {
            return Err(UsbError::PhaseError);
        }
        if status == 1 {
            return Err(UsbError::CommandFailed);
        }
        Ok(Self {
            tag,
            residue,
            status,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BotState {
    Idle,
    CommandWrapper,
    DataIn,
    DataOut,
    StatusWrapper,
    Complete,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BotTransaction {
    state: BotState,
    transfer_length: usize,
    direction_in: bool,
}

impl BotTransaction {
    pub const fn new(transfer_length: usize, direction_in: bool) -> Self {
        Self {
            state: BotState::Idle,
            transfer_length,
            direction_in,
        }
    }

    pub const fn state(self) -> BotState {
        self.state
    }

    pub fn command_sent(&mut self) -> Result<(), UsbError> {
        if self.state != BotState::Idle {
            return Err(UsbError::InvalidBotState);
        }
        self.state = BotState::CommandWrapper;
        self.state = if self.transfer_length == 0 {
            BotState::StatusWrapper
        } else if self.direction_in {
            BotState::DataIn
        } else {
            BotState::DataOut
        };
        Ok(())
    }

    pub fn data_completed(&mut self, direction_in: bool) -> Result<(), UsbError> {
        let expected = if self.direction_in {
            BotState::DataIn
        } else {
            BotState::DataOut
        };
        if self.state != expected || direction_in != self.direction_in {
            self.state = BotState::Failed;
            return Err(UsbError::InvalidBotState);
        }
        self.state = BotState::StatusWrapper;
        Ok(())
    }

    pub fn status_completed(&mut self, successful: bool) -> Result<(), UsbError> {
        if self.state != BotState::StatusWrapper {
            self.state = BotState::Failed;
            return Err(UsbError::InvalidBotState);
        }
        self.state = if successful {
            BotState::Complete
        } else {
            BotState::Failed
        };
        if successful {
            Ok(())
        } else {
            Err(UsbError::CommandFailed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: [u8; 32] = [
        9, 2, 32, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 2, 8, 6, 0x50, 0, 7, 5, 0x81, 2, 64, 0, 0, 7,
        5, 0x02, 2, 64, 0, 0,
    ];

    #[test]
    fn parses_mass_storage_device_and_bulk_endpoints() {
        let descriptor = [
            18, 1, 0, 2, 0, 0, 0, 64, 0x34, 0x12, 0x78, 0x56, 0, 1, 0, 0, 0, 1,
        ];
        assert_eq!(
            UsbDeviceDescriptor::parse(&descriptor).unwrap().vendor_id,
            0x1234
        );
        assert_eq!(
            parse_mass_storage_endpoints(&CONFIG).unwrap(),
            MassStorageEndpoints {
                configuration_value: 1,
                interface_number: 0,
                interface_alternate: 0,
                bulk_in_address: 0x81,
                bulk_out_address: 0x02,
                bulk_in_max_packet: 64,
                bulk_out_max_packet: 64,
            }
        );
    }

    #[test]
    fn rejects_truncated_and_malformed_descriptors() {
        assert_eq!(
            UsbDeviceDescriptor::parse(&[18, 1]),
            Err(UsbError::TruncatedDescriptor)
        );
        let mut broken = CONFIG;
        broken[18] = 0;
        assert_eq!(
            parse_mass_storage_endpoints(&broken),
            Err(UsbError::InvalidDescriptor)
        );
    }

    #[test]
    fn scsi_commands_encode_big_endian_lba_and_counts() {
        let mut cdb = [0; SCSI_CDB_LENGTH];
        scsi_read_10(&mut cdb, 0x1234_5678, 0x2345).unwrap();
        assert_eq!(
            &cdb[..10],
            &[0x28, 0, 0x12, 0x34, 0x56, 0x78, 0, 0x23, 0x45, 0]
        );
        scsi_write_10(&mut cdb, 7, 1).unwrap();
        assert_eq!(cdb[0], 0x2a);
        scsi_inquiry(&mut cdb, 36);
        assert_eq!([cdb[0], cdb[4]], [0x12, 36]);
        scsi_test_unit_ready(&mut cdb);
        assert_eq!(cdb[0], 0);
        scsi_read_capacity_10(&mut cdb);
        assert_eq!(cdb[0], 0x25);
        scsi_synchronize_cache_10(&mut cdb);
        assert_eq!(cdb[0], 0x35);
        assert_eq!(
            scsi_read_10(&mut cdb, u32::MAX as u64 + 1, 1),
            Err(UsbError::InvalidLba)
        );
    }

    #[test]
    fn validates_bulk_wrappers_states_and_capacity_boundaries() {
        let mut cbw_bytes = [0; BOT_CBW_LENGTH];
        let cbw = CommandBlockWrapper {
            tag: 3,
            transfer_length: 512,
            direction_in: true,
            lun: 0,
            cdb: [0x28; SCSI_CDB_LENGTH],
            cdb_length: 10,
        };
        cbw.encode(&mut cbw_bytes).unwrap();
        assert_eq!(&cbw_bytes[..4], b"USBC");
        let mut csw = [0; BOT_CSW_LENGTH];
        csw[..4].copy_from_slice(&0x5342_5355u32.to_le_bytes());
        csw[4..8].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(CommandStatusWrapper::parse(&csw, 3).unwrap().residue, 0);
        csw[4] = 9;
        assert_eq!(
            CommandStatusWrapper::parse(&csw, 3),
            Err(UsbError::InvalidCsw)
        );

        let mut bot = BotTransaction::new(512, true);
        bot.command_sent().unwrap();
        assert_eq!(bot.state(), BotState::DataIn);
        bot.data_completed(false).unwrap_err();
        assert_eq!(bot.state(), BotState::Failed);

        let info = StorageInfo {
            block_size: 512,
            block_count: 16,
            removable: true,
        };
        assert_eq!(validate_transfer(info, 15, 512), Ok(1));
        assert_eq!(validate_transfer(info, 16, 512), Err(UsbError::InvalidLba));
        assert_eq!(
            validate_transfer(info, 0, 513),
            Err(UsbError::InvalidTransferLength)
        );
    }

    #[test]
    fn bot_success_and_command_failure_have_terminal_states() {
        let mut success = BotTransaction::new(0, false);
        success.command_sent().unwrap();
        success.status_completed(true).unwrap();
        assert_eq!(success.state(), BotState::Complete);

        let mut failed = BotTransaction::new(0, false);
        failed.command_sent().unwrap();
        assert_eq!(failed.status_completed(false), Err(UsbError::CommandFailed));
        assert_eq!(failed.state(), BotState::Failed);
    }

    #[test]
    fn rejects_invalid_cbw_and_failed_or_phase_error_csw() {
        let mut cbw = [0; BOT_CBW_LENGTH];
        assert_eq!(
            CommandBlockWrapper {
                tag: 0,
                transfer_length: 0,
                direction_in: false,
                lun: 0,
                cdb: [0; SCSI_CDB_LENGTH],
                cdb_length: 6,
            }
            .encode(&mut cbw),
            Err(UsbError::InvalidCbw)
        );

        let mut csw = [0; BOT_CSW_LENGTH];
        csw[..4].copy_from_slice(&0x5342_5355u32.to_le_bytes());
        csw[4..8].copy_from_slice(&4u32.to_le_bytes());
        csw[12] = 1;
        assert_eq!(
            CommandStatusWrapper::parse(&csw, 4),
            Err(UsbError::CommandFailed)
        );
        csw[12] = 2;
        assert_eq!(
            CommandStatusWrapper::parse(&csw, 4),
            Err(UsbError::PhaseError)
        );
        csw[12] = 0;
        assert_eq!(
            CommandStatusWrapper::parse(&csw, 5),
            Err(UsbError::InvalidCsw)
        );
    }

    #[test]
    fn bot_rejects_wrong_data_direction_and_transfer_overflow() {
        let mut bot = BotTransaction::new(512, false);
        bot.command_sent().unwrap();
        assert_eq!(bot.data_completed(true), Err(UsbError::InvalidBotState));
        assert_eq!(bot.state(), BotState::Failed);

        let info = StorageInfo {
            block_size: 512,
            block_count: u64::MAX,
            removable: true,
        };
        assert_eq!(
            validate_transfer(info, u32::MAX as u64, 1024),
            Err(UsbError::InvalidLba)
        );
        assert_eq!(
            validate_transfer(info, u64::MAX, 512),
            Err(UsbError::InvalidLba)
        );
    }
}
