use crate::applications::PackageVersion;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryAction {
    RestorePackage,
    RestoreConfiguration,
    RestoreDriver,
    SafeMode,
    DiagnosticReport,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryPoint {
    pub package_name_hash: [u8; 32],
    pub previous: PackageVersion,
    pub target: PackageVersion,
    pub action: RecoveryAction,
    pub completed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryError {
    CapacityReached,
    NotFound,
    Unauthorized,
}

pub struct RecoveryManager<const LIMIT: usize> {
    points: [Option<RecoveryPoint>; LIMIT],
    count: usize,
}

impl<const LIMIT: usize> RecoveryManager<LIMIT> {
    pub const fn new() -> Self {
        Self {
            points: [None; LIMIT],
            count: 0,
        }
    }

    pub fn record(&mut self, point: RecoveryPoint) -> Result<(), RecoveryError> {
        if self.count == LIMIT {
            return Err(RecoveryError::CapacityReached);
        }
        self.points[self.count] = Some(point);
        self.count += 1;
        Ok(())
    }

    pub fn complete(&mut self, index: usize) -> Result<(), RecoveryError> {
        let point = self.points.get_mut(index).and_then(|p| p.as_mut()).ok_or(RecoveryError::NotFound)?;
        point.completed = true;
        Ok(())
    }

    pub fn points(&self) -> impl Iterator<Item = RecoveryPoint> + '_ {
        self.points[..self.count].iter().flatten().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_point_can_be_recorded_and_completed() {
        let mut recovery = RecoveryManager::<2>::new();
        recovery.record(RecoveryPoint {
            package_name_hash: [7; 32],
            previous: PackageVersion::new(1, 0, 0),
            target: PackageVersion::new(2, 0, 0),
            action: RecoveryAction::RestorePackage,
            completed: false,
        }).unwrap();
        recovery.complete(0).unwrap();
        assert!(recovery.points().next().unwrap().completed);
    }
}
