use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use crate::applications::{sha256, PackageManifest, PackageVersion};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateWorkflow {
    Auto,
    Micro,
    Glide,
    Subsystem,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateComponent {
    Kernel,
    Driver,
    Application,
    Service,
    Desktop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateState {
    Discovered,
    Downloading,
    Interrupted,
    Verified,
    Installing,
    Installed,
    Failed,
    RolledBack,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UpdateMetadata {
    pub package_name_hash: [u8; 32],
    pub current: PackageVersion,
    pub target: PackageVersion,
    pub workflow: UpdateWorkflow,
    pub component: UpdateComponent,
    pub payload_len: u64,
    pub payload_sha256: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DownloadState {
    Empty,
    Partial { received: u64, expected: u64 },
    Complete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignatureKey {
    pub key_id: [u8; 16],
    pub public_key: [u8; 32],
    pub active: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UpdateHistoryRecord {
    pub metadata: UpdateMetadata,
    pub state: UpdateState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateError {
    CapacityReached,
    NotFound,
    InvalidMetadata,
    Downgrade,
    HashMismatch,
    SignatureMismatch,
    KeyNotTrusted,
    InterruptedDownload,
    PayloadTooLarge,
    SequenceExhausted,
}

pub struct UpdateManager<const LIMIT: usize, const KEYS: usize> {
    updates: [Option<UpdateHistoryRecord>; LIMIT],
    count: usize,
    download: DownloadState,
    keys: [Option<SignatureKey>; KEYS],
    key_count: usize,
}

impl<const LIMIT: usize, const KEYS: usize> UpdateManager<LIMIT, KEYS> {
    pub const fn new() -> Self {
        Self {
            updates: [None; LIMIT],
            count: 0,
            download: DownloadState::Empty,
            keys: [None; KEYS],
            key_count: 0,
        }
    }

    pub fn trust_key(&mut self, key: SignatureKey) -> Result<(), UpdateError> {
        if self.key_count == KEYS {
            return Err(UpdateError::CapacityReached);
        }
        self.keys[self.key_count] = Some(key);
        self.key_count += 1;
        Ok(())
    }

    pub fn discover(&mut self, metadata: UpdateMetadata) -> Result<(), UpdateError> {
        if metadata.target.compare(metadata.current) != core::cmp::Ordering::Greater {
            return Err(UpdateError::Downgrade);
        }
        if self.count == LIMIT {
            return Err(UpdateError::CapacityReached);
        }
        self.updates[self.count] = Some(UpdateHistoryRecord {
            metadata,
            state: UpdateState::Discovered,
        });
        self.count += 1;
        Ok(())
    }

    pub fn begin_download(&mut self, index: usize, payload_len: u64) -> Result<(), UpdateError> {
        let record = self.updates.get(index).and_then(|u| u.as_ref()).ok_or(UpdateError::NotFound)?;
        if payload_len != record.metadata.payload_len {
            return Err(UpdateError::PayloadTooLarge);
        }
        self.download = DownloadState::Partial { received: 0, expected: payload_len };
        Ok(())
    }

    pub fn resume_download(&mut self, index: usize, received: u64) -> Result<(), UpdateError> {
        let record = self.updates.get(index).and_then(|u| u.as_ref()).ok_or(UpdateError::NotFound)?;
        if received > record.metadata.payload_len {
            return Err(UpdateError::PayloadTooLarge);
        }
        self.download = if received == record.metadata.payload_len {
            DownloadState::Complete
        } else {
            DownloadState::Partial { received, expected: record.metadata.payload_len }
        };
        Ok(())
    }

    pub fn verify_payload(
        &mut self,
        index: usize,
        payload: &[u8],
        signature: &[u8; 64],
        key_id: &[u8; 16],
    ) -> Result<(), UpdateError> {
        let record = self.updates.get_mut(index).and_then(|u| u.as_mut()).ok_or(UpdateError::NotFound)?;
        if payload.len() as u64 != record.metadata.payload_len {
            return Err(UpdateError::PayloadTooLarge);
        }
        if sha256(payload) != record.metadata.payload_sha256 {
            return Err(UpdateError::HashMismatch);
        }
        let key = self.keys[..self.key_count]
            .iter()
            .flatten()
            .find(|key| key.active && key.key_id == *key_id)
            .ok_or(UpdateError::KeyNotTrusted)?;
        let verifying_key = VerifyingKey::from_bytes(&key.public_key)
            .map_err(|_| UpdateError::KeyNotTrusted)?;
        let signature = Signature::from_bytes(signature);
        verifying_key
            .verify(payload, &signature)
            .map_err(|_| UpdateError::SignatureMismatch)?;
        record.state = UpdateState::Verified;
        self.download = DownloadState::Complete;
        Ok(())
    }

    pub fn set_state(&mut self, index: usize, state: UpdateState) -> Result<(), UpdateError> {
        let record = self.updates.get_mut(index).and_then(|u| u.as_mut()).ok_or(UpdateError::NotFound)?;
        record.state = state;
        Ok(())
    }

    pub fn history(&self) -> impl Iterator<Item = UpdateHistoryRecord> + '_ {
        self.updates[..self.count].iter().flatten().copied()
    }

    pub fn download(&self) -> DownloadState {
        self.download
    }

    pub fn metadata_from_manifest(
        manifest: PackageManifest,
        workflow: UpdateWorkflow,
        component: UpdateComponent,
        current: PackageVersion,
    ) -> Result<UpdateMetadata, UpdateError> {
        if manifest.payload_len == 0 {
            return Err(UpdateError::InvalidMetadata);
        }
        let name_hash = sha256(
            manifest.name().ok_or(UpdateError::InvalidMetadata)?.as_bytes(),
        );
        Ok(UpdateMetadata {
            package_name_hash: name_hash,
            current,
            target: manifest.version,
            workflow,
            component,
            payload_len: manifest.payload_len,
            payload_sha256: manifest.sha256,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_download_can_resume_and_payload_hash_is_enforced() {
        let mut manager = UpdateManager::<4, 2>::new();
        let metadata = UpdateMetadata {
            package_name_hash: [1; 32],
            current: PackageVersion::new(1, 0, 0),
            target: PackageVersion::new(1, 1, 0),
            workflow: UpdateWorkflow::Micro,
            component: UpdateComponent::Driver,
            payload_len: 4,
            payload_sha256: sha256(b"good"),
        };
        manager.discover(metadata).unwrap();
        manager.begin_download(0, 4).unwrap();
        manager.resume_download(0, 2).unwrap();
        assert_eq!(manager.download(), DownloadState::Partial { received: 2, expected: 4 });
        let bad_signature = [0u8; 64];
        assert_eq!(
            manager.verify_payload(0, b"bad!", &bad_signature, &[0u8; 16]),
            Err(UpdateError::HashMismatch)
        );
    }
}
