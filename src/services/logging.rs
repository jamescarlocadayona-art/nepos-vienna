use crate::security::{AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

use super::{BoundedText, TextError};

pub const MAX_LOG_SOURCE: usize = 32;
pub const MAX_LOG_MESSAGE: usize = 128;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
    Critical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LogRecord {
    pub sequence: u64,
    pub timestamp_ms: Option<u64>,
    pub level: LogLevel,
    pub source: BoundedText<MAX_LOG_SOURCE>,
    pub message: BoundedText<MAX_LOG_MESSAGE>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogError {
    InvalidSource(TextError),
    InvalidMessage(TextError),
    CapacityZero,
    SequenceExhausted,
    NotAuthorized,
}

impl From<SecurityError> for LogError {
    fn from(_: SecurityError) -> Self {
        Self::NotAuthorized
    }
}

pub struct LogStore<const LIMIT: usize> {
    records: [Option<LogRecord>; LIMIT],
    next: usize,
    len: usize,
    next_sequence: u64,
    overwritten: u64,
}

impl<const LIMIT: usize> LogStore<LIMIT> {
    pub const fn new() -> Self {
        Self {
            records: [None; LIMIT],
            next: 0,
            len: 0,
            next_sequence: 1,
            overwritten: 0,
        }
    }

    pub fn append(
        &mut self,
        timestamp_ms: Option<u64>,
        level: LogLevel,
        source: &str,
        message: &str,
    ) -> Result<u64, LogError> {
        if LIMIT == 0 {
            return Err(LogError::CapacityZero);
        }
        let source = BoundedText::new(source).map_err(LogError::InvalidSource)?;
        let message = BoundedText::new(message).map_err(LogError::InvalidMessage)?;
        let sequence = self.next_sequence;
        self.next_sequence = self
            .next_sequence
            .checked_add(1)
            .ok_or(LogError::SequenceExhausted)?;
        if self.len == LIMIT {
            self.overwritten = self.overwritten.saturating_add(1);
        } else {
            self.len += 1;
        }
        self.records[self.next] = Some(LogRecord {
            sequence,
            timestamp_ms,
            level,
            source,
            message,
        });
        self.next = (self.next + 1) % LIMIT;
        Ok(sequence)
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn overwritten(&self) -> u64 {
        self.overwritten
    }

    pub(crate) fn records(&self) -> impl Iterator<Item = LogRecord> + '_ {
        (0..self.len).filter_map(|offset| self.record_at(offset))
    }

    pub fn records_authorized<'a>(
        &'a self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<impl Iterator<Item = LogRecord> + 'a, LogError> {
        accounts.authorize(principal, Capability::ReadSystemLogs)?;
        Ok(self.records())
    }

    fn record_at(&self, offset: usize) -> Option<LogRecord> {
        if LIMIT == 0 || offset >= self.len {
            return None;
        }
        let oldest = if self.len == LIMIT { self.next } else { 0 };
        self.records[(oldest + offset) % LIMIT]
    }
}

impl<const LIMIT: usize> Default for LogStore<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_log_rotates_without_losing_order_or_severity() {
        let mut logs = LogStore::<2>::new();
        logs.append(Some(1), LogLevel::Info, "boot", "started")
            .unwrap();
        logs.append(None, LogLevel::Warning, "pci", "device skipped")
            .unwrap();
        logs.append(Some(3), LogLevel::Error, "service", "start failed")
            .unwrap();

        let records: std::vec::Vec<_> = logs.records().collect();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].sequence, 2);
        assert_eq!(records[1].sequence, 3);
        assert_eq!(records[1].level, LogLevel::Error);
        assert_eq!(records[1].message.as_str(), "start failed");
        assert_eq!(logs.overwritten(), 1);
    }

    #[test]
    fn zero_capacity_and_invalid_text_are_reported() {
        assert_eq!(
            LogStore::<0>::new().append(None, LogLevel::Info, "boot", "ready"),
            Err(LogError::CapacityZero)
        );
        assert_eq!(
            LogStore::<1>::new().append(None, LogLevel::Info, "", "ready"),
            Err(LogError::InvalidSource(TextError::Empty))
        );
    }
}
