use crate::services::{LogLevel, LogStore};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecuritySeverity {
    Info,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecurityEventKind {
    AuthenticationFailure,
    UnauthorizedAccess,
    ApplicationPermissionViolation,
    DriverFailure,
    FirewallEvent,
    SuspiciousProcess,
    ConfigurationChange,
    UpdateVerificationFailure,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SecurityEvent {
    pub sequence: u64,
    pub timestamp_ms: u64,
    pub severity: SecuritySeverity,
    pub kind: SecurityEventKind,
}

pub struct SecurityMonitor<const LIMIT: usize> {
    events: [Option<SecurityEvent>; LIMIT],
    next: usize,
    len: usize,
    next_sequence: u64,
}

impl<const LIMIT: usize> SecurityMonitor<LIMIT> {
    pub const fn new() -> Self {
        Self {
            events: [None; LIMIT],
            next: 0,
            len: 0,
            next_sequence: 1,
        }
    }

    pub fn record(
        &mut self,
        timestamp_ms: u64,
        severity: SecuritySeverity,
        kind: SecurityEventKind,
    ) -> Result<u64, ()> {
        if LIMIT == 0 {
            return Err(());
        }
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.checked_add(1).ok_or(())?;
        if self.len == LIMIT {
            self.events[self.next] = Some(SecurityEvent {
                sequence,
                timestamp_ms,
                severity,
                kind,
            });
            self.next = (self.next + 1) % LIMIT;
        } else {
            let index = (self.next + self.len) % LIMIT;
            self.events[index] = Some(SecurityEvent {
                sequence,
                timestamp_ms,
                severity,
                kind,
            });
            self.len += 1;
        }
        Ok(sequence)
    }

    pub fn events(&self) -> impl Iterator<Item = SecurityEvent> + '_ {
        let oldest = if self.len == LIMIT { self.next } else { 0 };
        (0..self.len).filter_map(move |offset| self.events[(oldest + offset) % LIMIT])
    }

    pub fn clear(&mut self) {
        self.events = [None; LIMIT];
        self.next = 0;
        self.len = 0;
    }
}

impl<const LIMIT: usize> Default for SecurityMonitor<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const LIMIT: usize> SecurityMonitor<LIMIT> {
    pub fn mirror_to_log(
        &self,
        log: &mut LogStore<128>,
        timestamp_ms: u64,
    ) -> Result<(), ()> {
        let level = |event: SecurityEvent| match event.severity {
            SecuritySeverity::Info => LogLevel::Info,
            SecuritySeverity::Warning => LogLevel::Warning,
            SecuritySeverity::Critical => LogLevel::Critical,
        };
        for event in self.events() {
            let source = match event.kind {
                SecurityEventKind::AuthenticationFailure => "auth",
                SecurityEventKind::UnauthorizedAccess => "access",
                SecurityEventKind::ApplicationPermissionViolation => "application",
                SecurityEventKind::DriverFailure => "driver",
                SecurityEventKind::FirewallEvent => "firewall",
                SecurityEventKind::SuspiciousProcess => "process",
                SecurityEventKind::ConfigurationChange => "config",
                SecurityEventKind::UpdateVerificationFailure => "update",
            };
            log.append(Some(timestamp_ms), level(event), source, "security event")
                .map_err(|_| ())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn security_monitor_bounded_ring_preserves_newest_events() {
        let mut monitor = SecurityMonitor::<2>::new();
        monitor.record(1, SecuritySeverity::Info, SecurityEventKind::ConfigurationChange).unwrap();
        monitor.record(2, SecuritySeverity::Warning, SecurityEventKind::FirewallEvent).unwrap();
        monitor.record(3, SecuritySeverity::Critical, SecurityEventKind::UnauthorizedAccess).unwrap();
        let mut events = monitor.events();
        assert_eq!(events.next().map(|event| event.sequence), Some(2));
        assert_eq!(events.next().map(|event| event.sequence), Some(3));
        assert_eq!(events.next(), None);
    }
}
