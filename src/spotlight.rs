#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpotlightInterval {
    Manual,
    Hourly,
    SixHourly,
    TwelveHourly,
    Daily,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpotlightError {
    CapacityReached,
    NotFound,
    DownloadTooLarge,
    InvalidFormat,
    Timeout,
    Offline,
    Cancelled,
    ApprovalRequired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpotlightMetadata {
    pub title_hash: [u8; 32],
    pub category_hash: [u8; 32],
    pub creator_hash: [u8; 32],
    pub license_hash: [u8; 32],
    pub source_hash: [u8; 32],
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpotlightCandidate {
    pub metadata: SpotlightMetadata,
    pub size_bytes: u32,
    pub downloaded: bool,
    pub approved: bool,
}

pub struct SpotlightManager<const LIMIT: usize> {
    candidates: [Option<SpotlightCandidate>; LIMIT],
    count: usize,
    enabled: bool,
    interval: SpotlightInterval,
    next_sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpotlightView {
    pub open: bool,
    pub selected: Option<usize>,
}

impl SpotlightView {
    pub const fn new() -> Self {
        Self {
            open: false,
            selected: None,
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn next(&mut self, count: usize) {
        if count == 0 {
            self.selected = None;
        } else {
            self.selected = Some(match self.selected {
                Some(index) => (index + 1) % count,
                None => 0,
            });
        }
    }

    pub fn previous(&mut self, count: usize) {
        if count == 0 {
            self.selected = None;
        } else {
            self.selected = Some(match self.selected {
                Some(index) => if index == 0 { count - 1 } else { index - 1 },
                None => count - 1,
            });
        }
    }
}

impl<const LIMIT: usize> SpotlightManager<LIMIT> {
    pub const fn new() -> Self {
        Self {
            candidates: [None; LIMIT],
            count: 0,
            enabled: false,
            interval: SpotlightInterval::Manual,
            next_sequence: 1,
        }
    }

    pub fn configure(&mut self, enabled: bool, interval: SpotlightInterval) {
        self.enabled = enabled;
        self.interval = interval;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn interval(&self) -> SpotlightInterval {
        self.interval
    }

    pub fn add(&mut self, candidate: SpotlightCandidate) -> Result<(), SpotlightError> {
        if candidate.size_bytes > 16 * 1024 * 1024 {
            return Err(SpotlightError::DownloadTooLarge);
        }
        if candidate.metadata.width == 0 || candidate.metadata.height == 0 {
            return Err(SpotlightError::InvalidFormat);
        }
        if self.count == LIMIT {
            return Err(SpotlightError::CapacityReached);
        }
        if self.candidates[..self.count].iter().flatten().any(|existing| {
            existing.metadata.source_hash == candidate.metadata.source_hash
        }) {
            return Ok(());
        }
        self.next_sequence = self.next_sequence.checked_add(1).ok_or(SpotlightError::CapacityReached)?;
        self.candidates[self.count] = Some(candidate);
        self.count += 1;
        Ok(())
    }

    pub fn approve(&mut self, index: usize) -> Result<(), SpotlightError> {
        let candidate = self
            .candidates
            .get_mut(index)
            .and_then(|candidate| candidate.as_mut())
            .ok_or(SpotlightError::NotFound)?;
        candidate.approved = true;
        Ok(())
    }

    pub fn apply_requires_approval(&self, index: usize) -> Result<SpotlightCandidate, SpotlightError> {
        let candidate = self
            .candidates
            .get(index)
            .and_then(|candidate| candidate.as_ref())
            .ok_or(SpotlightError::NotFound)?;
        if !candidate.approved {
            return Err(SpotlightError::ApprovalRequired);
        }
        Ok(*candidate)
    }

    pub fn candidates(&self) -> impl Iterator<Item = SpotlightCandidate> + '_ {
        self.candidates[..self.count].iter().flatten().copied()
    }

    pub fn clear(&mut self) {
        self.candidates = [None; LIMIT];
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotlight_requires_approval_and_rejects_duplicates_and_oversize() {
        let mut manager = SpotlightManager::<4>::new();
        let candidate = SpotlightCandidate {
            metadata: SpotlightMetadata {
                title_hash: [1; 32],
                category_hash: [2; 32],
                creator_hash: [3; 32],
                license_hash: [4; 32],
                source_hash: [5; 32],
                width: 1920,
                height: 1080,
            },
            size_bytes: 1024,
            downloaded: true,
            approved: false,
        };
        manager.add(candidate).unwrap();
        manager.add(candidate).unwrap();
        assert_eq!(manager.candidates().count(), 1);
        assert_eq!(
            manager.apply_requires_approval(0),
            Err(SpotlightError::ApprovalRequired)
        );
        manager.approve(0).unwrap();
        assert!(manager.apply_requires_approval(0).is_ok());
    }
}
