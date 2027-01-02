use crate::security::{AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

pub const MAX_SERVICE_DEPENDENCIES: usize = 8;
pub const MAX_SERVICES: usize = 32;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ServiceId(u16);

impl ServiceId {
    pub const fn new(value: u16) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupMode {
    Automatic,
    Manual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RestartPolicy {
    pub max_retries: u8,
    pub initial_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl RestartPolicy {
    pub const NEVER: Self = Self {
        max_retries: 0,
        initial_delay_ms: 0,
        max_delay_ms: 0,
    };

    pub const fn new(max_retries: u8, initial_delay_ms: u64, max_delay_ms: u64) -> Option<Self> {
        if (max_retries == 0 && (initial_delay_ms != 0 || max_delay_ms != 0))
            || (max_retries > 0 && (initial_delay_ms == 0 || max_delay_ms < initial_delay_ms))
        {
            None
        } else {
            Some(Self {
                max_retries,
                initial_delay_ms,
                max_delay_ms,
            })
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceDescriptor {
    pub id: ServiceId,
    pub name: &'static str,
    pub description: &'static str,
    pub startup: StartupMode,
    pub dependencies: &'static [ServiceId],
    pub restart: RestartPolicy,
    pub critical: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceState {
    Registered,
    Initializing,
    Initialized,
    Starting,
    Running,
    Stopping,
    Stopped,
    Failed,
    Disabled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceError {
    InvalidDescriptor,
    DuplicateId,
    CapacityReached,
    ServiceNotFound,
    DependencyNotFound,
    DependencyCycle,
    DependencyFailed,
    ServiceDisabled,
    InvalidState,
    ClockMovedBackwards,
    NotAuthorized,
    InitializationFailed,
    StartFailed,
    StopFailed,
    HealthCheckFailed,
    CriticalServiceProtected,
}

impl From<SecurityError> for ServiceError {
    fn from(_: SecurityError) -> Self {
        Self::NotAuthorized
    }
}

pub trait ManagedService: Sync {
    fn descriptor(&self) -> &'static ServiceDescriptor;

    fn initialize(&self) -> Result<(), ServiceError>;

    fn start(&self) -> Result<(), ServiceError>;

    fn stop(&self) -> Result<(), ServiceError>;

    fn health_check(&self) -> Result<(), ServiceError> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceStatus {
    pub id: ServiceId,
    pub name: &'static str,
    pub description: &'static str,
    pub startup: StartupMode,
    pub dependencies: &'static [ServiceId],
    pub state: ServiceState,
    pub failures: u8,
    pub retry_at_ms: Option<u64>,
    pub last_error: Option<ServiceError>,
    pub critical: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PollReport {
    pub checked: usize,
    pub failed: usize,
    pub recovered: usize,
    pub last_failure: Option<ServiceFailure>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceFailure {
    pub service_id: ServiceId,
    pub error: ServiceError,
}

#[derive(Clone, Copy)]
struct Entry {
    service: &'static dyn ManagedService,
    startup: StartupMode,
    state: ServiceState,
    failures: u8,
    retry_at_ms: Option<u64>,
    last_error: Option<ServiceError>,
}

impl Entry {
    fn status(self) -> ServiceStatus {
        let descriptor = self.service.descriptor();
        ServiceStatus {
            id: descriptor.id,
            name: descriptor.name,
            description: descriptor.description,
            startup: self.startup,
            dependencies: descriptor.dependencies,
            state: self.state,
            failures: self.failures,
            retry_at_ms: self.retry_at_ms,
            last_error: self.last_error,
            critical: descriptor.critical,
        }
    }
}

pub struct ServiceManager<const LIMIT: usize> {
    entries: [Option<Entry>; LIMIT],
    count: usize,
    last_now_ms: Option<u64>,
}

impl<const LIMIT: usize> ServiceManager<LIMIT> {
    pub const fn new() -> Self {
        Self {
            entries: [None; LIMIT],
            count: 0,
            last_now_ms: None,
        }
    }

    pub fn register(&mut self, service: &'static dyn ManagedService) -> Result<(), ServiceError> {
        let descriptor = service.descriptor();
        if descriptor.id.get() == 0
            || descriptor.name.is_empty()
            || descriptor.dependencies.len() > MAX_SERVICE_DEPENDENCIES
            || descriptor
                .dependencies
                .iter()
                .enumerate()
                .any(|(index, dependency)| {
                    *dependency == descriptor.id
                        || descriptor.dependencies[..index].contains(dependency)
                })
            || descriptor.restart.max_retries == 0
                && (descriptor.restart.initial_delay_ms != 0
                    || descriptor.restart.max_delay_ms != 0)
            || descriptor.restart.max_retries > 0
                && (descriptor.restart.initial_delay_ms == 0
                    || descriptor.restart.max_delay_ms < descriptor.restart.initial_delay_ms)
        {
            return Err(ServiceError::InvalidDescriptor);
        }
        if self.find_index(descriptor.id).is_some() {
            return Err(ServiceError::DuplicateId);
        }
        if self.count == LIMIT || self.count == MAX_SERVICES {
            return Err(ServiceError::CapacityReached);
        }
        self.entries[self.count] = Some(Entry {
            service,
            startup: descriptor.startup,
            state: ServiceState::Registered,
            failures: 0,
            retry_at_ms: None,
            last_error: None,
        });
        self.count += 1;
        Ok(())
    }

    pub fn status(&self, id: ServiceId) -> Option<ServiceStatus> {
        self.find(id).copied().map(Entry::status)
    }

    pub fn statuses(&self) -> impl Iterator<Item = ServiceStatus> + '_ {
        self.entries[..self.count]
            .iter()
            .flatten()
            .copied()
            .map(Entry::status)
    }

    pub fn start(&mut self, id: ServiceId, now_ms: u64) -> Result<(), ServiceError> {
        self.check_time(now_ms)?;
        self.start_inner(id, now_ms, 0)
    }

    pub fn start_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: ServiceId,
        now_ms: u64,
    ) -> Result<(), ServiceError> {
        accounts.authorize(principal, Capability::ManageServices)?;
        self.start(id, now_ms)
    }

    pub fn set_startup_mode_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: ServiceId,
        startup: StartupMode,
    ) -> Result<(), ServiceError> {
        accounts.authorize(principal, Capability::ManageServices)?;
        self.set_startup_mode(id, startup)
    }

    pub fn set_startup_mode(
        &mut self,
        id: ServiceId,
        startup: StartupMode,
    ) -> Result<(), ServiceError> {
        let index = self.find_index(id).ok_or(ServiceError::ServiceNotFound)?;
        let entry = self.entries[index]
            .as_mut()
            .ok_or(ServiceError::ServiceNotFound)?;
        if entry.service.descriptor().critical && startup != StartupMode::Automatic {
            return Err(ServiceError::CriticalServiceProtected);
        }
        entry.startup = startup;
        Ok(())
    }

    pub fn disable_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: ServiceId,
    ) -> Result<(), ServiceError> {
        accounts.authorize(principal, Capability::ManageServices)?;
        let index = self.find_index(id).ok_or(ServiceError::ServiceNotFound)?;
        if self.entries[index].is_some_and(|entry| entry.service.descriptor().critical) {
            return Err(ServiceError::CriticalServiceProtected);
        }
        if self.has_running_dependents(id) {
            return Err(ServiceError::DependencyFailed);
        }
        if self.entries[index].is_some_and(|entry| entry.state == ServiceState::Running) {
            self.stop(id)?;
        }
        self.entries[index]
            .as_mut()
            .ok_or(ServiceError::ServiceNotFound)?
            .state = ServiceState::Disabled;
        Ok(())
    }

    pub fn enable_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: ServiceId,
    ) -> Result<(), ServiceError> {
        accounts.authorize(principal, Capability::ManageServices)?;
        let index = self.find_index(id).ok_or(ServiceError::ServiceNotFound)?;
        let entry = self.entries[index]
            .as_mut()
            .ok_or(ServiceError::ServiceNotFound)?;
        if entry.state != ServiceState::Disabled {
            return Err(ServiceError::InvalidState);
        }
        entry.state = ServiceState::Registered;
        entry.failures = 0;
        entry.retry_at_ms = None;
        entry.last_error = None;
        Ok(())
    }

    pub fn start_automatic(&mut self, now_ms: u64) -> Result<usize, ServiceError> {
        self.check_time(now_ms)?;
        let automatic: [Option<ServiceId>; LIMIT] = core::array::from_fn(|index| {
            self.entries
                .get(index)
                .and_then(Option::as_ref)
                .and_then(|entry| {
                    (entry.startup == StartupMode::Automatic
                        && entry.state != ServiceState::Disabled)
                        .then_some(entry.service.descriptor().id)
                })
        });
        let mut started = 0;
        for id in automatic.into_iter().flatten() {
            if self
                .status(id)
                .is_some_and(|status| status.state != ServiceState::Running)
            {
                match self.start_inner(id, now_ms, 0) {
                    Ok(()) => started += 1,
                    Err(error) => {
                        if self.status(id).is_some_and(|status| status.critical) {
                            return Err(error);
                        }
                    }
                }
            }
        }
        Ok(started)
    }

    pub fn stop(&mut self, id: ServiceId) -> Result<(), ServiceError> {
        let index = self.find_index(id).ok_or(ServiceError::ServiceNotFound)?;
        let entry = self.entries[index].ok_or(ServiceError::ServiceNotFound)?;
        if entry.service.descriptor().critical {
            return Err(ServiceError::CriticalServiceProtected);
        }
        if entry.state != ServiceState::Running {
            return Err(ServiceError::InvalidState);
        }
        if self.has_running_dependents(id) {
            return Err(ServiceError::DependencyFailed);
        }
        self.entries[index].as_mut().unwrap().state = ServiceState::Stopping;
        match entry.service.stop() {
            Ok(()) => {
                let current = self.entries[index].as_mut().unwrap();
                current.state = ServiceState::Stopped;
                current.failures = 0;
                current.retry_at_ms = None;
                current.last_error = None;
                Ok(())
            }
            Err(error) => {
                self.record_terminal_failure(index, error);
                Err(error)
            }
        }
    }

    pub fn stop_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: ServiceId,
    ) -> Result<(), ServiceError> {
        accounts.authorize(principal, Capability::ManageServices)?;
        self.stop(id)
    }

    pub fn restart(&mut self, id: ServiceId, now_ms: u64) -> Result<(), ServiceError> {
        self.check_time(now_ms)?;
        let index = self.find_index(id).ok_or(ServiceError::ServiceNotFound)?;
        if self.entries[index].is_some_and(|entry| entry.service.descriptor().critical) {
            return Err(ServiceError::CriticalServiceProtected);
        }
        if self.has_running_dependents(id) {
            return Err(ServiceError::DependencyFailed);
        }
        if self.entries[index].is_some_and(|entry| entry.state == ServiceState::Running) {
            self.stop(id)?;
        }
        let entry = self.entries[index]
            .as_mut()
            .ok_or(ServiceError::ServiceNotFound)?;
        entry.state = ServiceState::Registered;
        entry.failures = 0;
        entry.retry_at_ms = None;
        entry.last_error = None;
        self.start_inner(id, now_ms, 0)
    }

    pub fn restart_authorized(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: ServiceId,
        now_ms: u64,
    ) -> Result<(), ServiceError> {
        accounts.authorize(principal, Capability::ManageServices)?;
        self.restart(id, now_ms)
    }

    pub fn stop_all(&mut self) -> Result<usize, ServiceError> {
        let ids: [Option<ServiceId>; LIMIT] = core::array::from_fn(|index| {
            self.entries
                .get(index)
                .and_then(Option::as_ref)
                .and_then(|entry| {
                    (entry.state == ServiceState::Running).then_some(entry.service.descriptor().id)
                })
        });
        let mut stopped = 0;
        loop {
            let mut progress = false;
            for id in ids.iter().flatten().copied().rev() {
                if self
                    .status(id)
                    .is_some_and(|status| status.state == ServiceState::Running)
                    && !self.has_running_dependents(id)
                {
                    self.stop(id)?;
                    stopped += 1;
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        if self
            .statuses()
            .any(|status| status.state == ServiceState::Running)
        {
            return Err(ServiceError::DependencyCycle);
        }
        Ok(stopped)
    }

    pub fn poll(&mut self, now_ms: u64) -> Result<PollReport, ServiceError> {
        self.check_time(now_ms)?;
        let ids: [Option<ServiceId>; LIMIT] = core::array::from_fn(|index| {
            self.entries
                .get(index)
                .and_then(Option::as_ref)
                .map(|entry| entry.service.descriptor().id)
        });
        let mut report = PollReport::default();
        for id in ids.into_iter().flatten() {
            let Some(index) = self.find_index(id) else {
                continue;
            };
            let entry = self.entries[index].ok_or(ServiceError::ServiceNotFound)?;
            if entry.state == ServiceState::Running {
                report.checked += 1;
                if let Err(error) = entry.service.health_check() {
                    report.failed += 1;
                    let dependent_error = self.stop_dependents(id).err();
                    let failure = match entry.service.stop() {
                        Ok(()) => {
                            let failure = dependent_error.unwrap_or(error);
                            self.record_failure(index, failure, now_ms);
                            failure
                        }
                        Err(stop_error) => {
                            self.record_terminal_failure(index, stop_error);
                            stop_error
                        }
                    };
                    report.last_failure = Some(ServiceFailure {
                        service_id: id,
                        error: failure,
                    });
                }
            }
        }
        for id in ids.into_iter().flatten() {
            let Some(index) = self.find_index(id) else {
                continue;
            };
            let entry = self.entries[index].ok_or(ServiceError::ServiceNotFound)?;
            if entry.state == ServiceState::Failed
                && entry.retry_at_ms.is_some_and(|retry_at| now_ms >= retry_at)
            {
                let current = self.entries[index].as_mut().unwrap();
                current.state = ServiceState::Registered;
                current.retry_at_ms = None;
                match self.start_inner(id, now_ms, 0) {
                    Ok(()) => report.recovered += 1,
                    Err(error) => {
                        report.failed += 1;
                        report.last_failure = Some(ServiceFailure {
                            service_id: id,
                            error,
                        });
                    }
                }
            }
        }
        Ok(report)
    }

    fn initialize_inner(&mut self, id: ServiceId, depth: usize) -> Result<(), ServiceError> {
        if depth >= LIMIT {
            return Err(ServiceError::DependencyCycle);
        }
        let index = self.find_index(id).ok_or(ServiceError::ServiceNotFound)?;
        let entry = self.entries[index].ok_or(ServiceError::ServiceNotFound)?;
        match entry.state {
            ServiceState::Initialized | ServiceState::Running | ServiceState::Starting => {
                return Ok(())
            }
            ServiceState::Initializing => return Err(ServiceError::DependencyCycle),
            ServiceState::Disabled => return Err(ServiceError::ServiceDisabled),
            ServiceState::Failed => {
                return Err(entry.last_error.unwrap_or(ServiceError::InvalidState))
            }
            ServiceState::Stopped => {
                self.entries[index].as_mut().unwrap().state = ServiceState::Initialized;
                return Ok(());
            }
            ServiceState::Registered => {}
            ServiceState::Stopping => return Err(ServiceError::InvalidState),
        }
        self.entries[index].as_mut().unwrap().state = ServiceState::Initializing;
        for dependency in entry.service.descriptor().dependencies {
            if self.find_index(*dependency).is_none() {
                self.entries[index].as_mut().unwrap().state = ServiceState::Failed;
                self.entries[index].as_mut().unwrap().last_error =
                    Some(ServiceError::DependencyNotFound);
                return Err(ServiceError::DependencyNotFound);
            }
            if let Err(error) = self.initialize_inner(*dependency, depth + 1) {
                self.entries[index].as_mut().unwrap().state = ServiceState::Failed;
                self.entries[index].as_mut().unwrap().last_error =
                    Some(ServiceError::DependencyFailed);
                return Err(error);
            }
        }
        match entry.service.initialize() {
            Ok(()) => {
                self.entries[index].as_mut().unwrap().state = ServiceState::Initialized;
                Ok(())
            }
            Err(error) => {
                self.entries[index].as_mut().unwrap().state = ServiceState::Failed;
                self.entries[index].as_mut().unwrap().last_error = Some(error);
                Err(error)
            }
        }
    }

    fn start_inner(
        &mut self,
        id: ServiceId,
        now_ms: u64,
        depth: usize,
    ) -> Result<(), ServiceError> {
        if depth >= LIMIT {
            return Err(ServiceError::DependencyCycle);
        }
        if self.find_index(id).is_none() {
            return Err(ServiceError::ServiceNotFound);
        }
        if let Err(error) = self.initialize_inner(id, depth) {
            if let Some(index) = self.find_index(id) {
                self.record_failure(index, error, now_ms);
            }
            return Err(error);
        }
        let index = self.find_index(id).ok_or(ServiceError::ServiceNotFound)?;
        let entry = self.entries[index].ok_or(ServiceError::ServiceNotFound)?;
        if entry.state == ServiceState::Running {
            return Ok(());
        }
        if entry.state == ServiceState::Starting {
            return Err(ServiceError::DependencyCycle);
        }
        if entry.state == ServiceState::Disabled {
            return Err(ServiceError::ServiceDisabled);
        }
        self.entries[index].as_mut().unwrap().state = ServiceState::Starting;
        for dependency in entry.service.descriptor().dependencies {
            if let Err(error) = self.start_inner(*dependency, now_ms, depth + 1) {
                self.record_failure(index, ServiceError::DependencyFailed, now_ms);
                return Err(error);
            }
        }
        match entry.service.start() {
            Ok(()) => {
                let current = self.entries[index].as_mut().unwrap();
                current.state = ServiceState::Running;
                current.failures = 0;
                current.retry_at_ms = None;
                current.last_error = None;
                Ok(())
            }
            Err(error) => {
                self.record_failure(index, error, now_ms);
                Err(error)
            }
        }
    }

    fn record_failure(&mut self, index: usize, error: ServiceError, now_ms: u64) {
        let entry = self.entries[index].as_mut().unwrap();
        entry.state = ServiceState::Failed;
        entry.failures = entry.failures.saturating_add(1);
        entry.last_error = Some(error);
        entry.retry_at_ms =
            retry_deadline(entry.service.descriptor().restart, entry.failures, now_ms);
    }

    fn record_terminal_failure(&mut self, index: usize, error: ServiceError) {
        let entry = self.entries[index].as_mut().unwrap();
        entry.state = ServiceState::Failed;
        entry.failures = entry.failures.saturating_add(1);
        entry.last_error = Some(error);
        entry.retry_at_ms = None;
    }

    fn check_time(&mut self, now_ms: u64) -> Result<(), ServiceError> {
        if self.last_now_ms.is_some_and(|last| now_ms < last) {
            return Err(ServiceError::ClockMovedBackwards);
        }
        self.last_now_ms = Some(now_ms);
        Ok(())
    }

    fn has_running_dependents(&self, id: ServiceId) -> bool {
        self.entries[..self.count].iter().flatten().any(|entry| {
            entry.state == ServiceState::Running
                && entry.service.descriptor().dependencies.contains(&id)
        })
    }

    fn stop_dependents(&mut self, id: ServiceId) -> Result<(), ServiceError> {
        let dependents: [Option<ServiceId>; LIMIT] = core::array::from_fn(|index| {
            self.entries
                .get(index)
                .and_then(Option::as_ref)
                .and_then(|entry| {
                    (entry.state == ServiceState::Running
                        && entry.service.descriptor().dependencies.contains(&id))
                    .then_some(entry.service.descriptor().id)
                })
        });
        let mut first_error = None;
        for dependent in dependents.into_iter().flatten() {
            if let Err(error) = self.stop_dependents(dependent) {
                first_error.get_or_insert(error);
            }
            if self
                .status(dependent)
                .is_some_and(|status| status.state == ServiceState::Running)
            {
                if let Err(error) = self.stop(dependent) {
                    first_error.get_or_insert(error);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn find(&self, id: ServiceId) -> Option<&Entry> {
        self.entries[..self.count]
            .iter()
            .flatten()
            .find(|entry| entry.service.descriptor().id == id)
    }

    fn find_index(&self, id: ServiceId) -> Option<usize> {
        self.entries[..self.count]
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.service.descriptor().id == id))
    }
}

impl<const LIMIT: usize> Default for ServiceManager<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

fn retry_deadline(policy: RestartPolicy, failures: u8, now_ms: u64) -> Option<u64> {
    if failures == 0 || failures > policy.max_retries {
        return None;
    }
    let shift = failures.saturating_sub(1).min(63) as u32;
    let delay = policy
        .initial_delay_ms
        .checked_shl(shift)
        .unwrap_or(u64::MAX)
        .min(policy.max_delay_ms);
    Some(now_ms.saturating_add(delay))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const BASE_ID: ServiceId = ServiceId(1);
    const APP_ID: ServiceId = ServiceId(2);
    const CYCLE_A_ID: ServiceId = ServiceId(3);
    const CYCLE_B_ID: ServiceId = ServiceId(4);
    const RECOVERY_ID: ServiceId = ServiceId(5);
    const CRITICAL_ID: ServiceId = ServiceId(6);
    const NO_DEPS: &[ServiceId] = &[];
    const APP_DEPS: &[ServiceId] = &[BASE_ID];
    const CYCLE_A_DEPS: &[ServiceId] = &[CYCLE_B_ID];
    const CYCLE_B_DEPS: &[ServiceId] = &[CYCLE_A_ID];

    static BASE_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
        id: BASE_ID,
        name: "base",
        description: "base test service",
        startup: StartupMode::Automatic,
        dependencies: NO_DEPS,
        restart: RestartPolicy::NEVER,
        critical: false,
    };
    static APP_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
        id: APP_ID,
        name: "app",
        description: "application test service",
        startup: StartupMode::Manual,
        dependencies: APP_DEPS,
        restart: RestartPolicy {
            max_retries: 2,
            initial_delay_ms: 10,
            max_delay_ms: 40,
        },
        critical: false,
    };
    static CYCLE_A_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
        id: CYCLE_A_ID,
        name: "cycle-a",
        description: "cycle a test service",
        startup: StartupMode::Manual,
        dependencies: CYCLE_A_DEPS,
        restart: RestartPolicy::NEVER,
        critical: false,
    };
    static CYCLE_B_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
        id: CYCLE_B_ID,
        name: "cycle-b",
        description: "cycle b test service",
        startup: StartupMode::Manual,
        dependencies: CYCLE_B_DEPS,
        restart: RestartPolicy::NEVER,
        critical: false,
    };
    static RECOVERY_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
        id: RECOVERY_ID,
        name: "recovery",
        description: "recovery test service",
        startup: StartupMode::Manual,
        dependencies: NO_DEPS,
        restart: RestartPolicy {
            max_retries: 2,
            initial_delay_ms: 10,
            max_delay_ms: 40,
        },
        critical: false,
    };
    static CRITICAL_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
        id: CRITICAL_ID,
        name: "critical",
        description: "critical test service",
        startup: StartupMode::Automatic,
        dependencies: NO_DEPS,
        restart: RestartPolicy::NEVER,
        critical: true,
    };

    struct TestService {
        descriptor: &'static ServiceDescriptor,
        fail_start: AtomicBool,
        fail_health: AtomicBool,
        starts: AtomicUsize,
        stops: AtomicUsize,
    }

    impl TestService {
        const fn new(descriptor: &'static ServiceDescriptor) -> Self {
            Self {
                descriptor,
                fail_start: AtomicBool::new(false),
                fail_health: AtomicBool::new(false),
                starts: AtomicUsize::new(0),
                stops: AtomicUsize::new(0),
            }
        }
    }

    impl ManagedService for TestService {
        fn descriptor(&self) -> &'static ServiceDescriptor {
            self.descriptor
        }
        fn initialize(&self) -> Result<(), ServiceError> {
            Ok(())
        }
        fn start(&self) -> Result<(), ServiceError> {
            self.starts.fetch_add(1, Ordering::Relaxed);
            if self.fail_start.load(Ordering::Relaxed) {
                Err(ServiceError::StartFailed)
            } else {
                Ok(())
            }
        }
        fn stop(&self) -> Result<(), ServiceError> {
            self.stops.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn health_check(&self) -> Result<(), ServiceError> {
            if self.fail_health.load(Ordering::Relaxed) {
                Err(ServiceError::HealthCheckFailed)
            } else {
                Ok(())
            }
        }
    }

    static BASE: TestService = TestService::new(&BASE_DESCRIPTOR);
    static APP: TestService = TestService::new(&APP_DESCRIPTOR);
    static CYCLE_A: TestService = TestService::new(&CYCLE_A_DESCRIPTOR);
    static CYCLE_B: TestService = TestService::new(&CYCLE_B_DESCRIPTOR);
    static RECOVERY: TestService = TestService::new(&RECOVERY_DESCRIPTOR);
    static CRITICAL: TestService = TestService::new(&CRITICAL_DESCRIPTOR);

    #[test]
    fn starts_dependencies_first_and_stops_them_after_dependents() {
        let mut manager = ServiceManager::<4>::new();
        manager.register(&APP).unwrap();
        manager.register(&BASE).unwrap();

        assert_eq!(manager.start(APP_ID, 1), Ok(()));
        assert_eq!(
            manager.status(BASE_ID).unwrap().state,
            ServiceState::Running
        );
        assert_eq!(manager.status(APP_ID).unwrap().state, ServiceState::Running);
        assert_eq!(manager.stop(BASE_ID), Err(ServiceError::DependencyFailed));
        assert_eq!(manager.stop_all(), Ok(2));
        assert_eq!(
            manager.status(BASE_ID).unwrap().state,
            ServiceState::Stopped
        );
        assert_eq!(manager.status(APP_ID).unwrap().state, ServiceState::Stopped);
    }

    #[test]
    fn rejects_dependency_cycles_and_clock_rollback() {
        let mut manager = ServiceManager::<4>::new();
        manager.register(&CYCLE_A).unwrap();
        manager.register(&CYCLE_B).unwrap();
        assert_eq!(
            manager.start(CYCLE_A_ID, 10),
            Err(ServiceError::DependencyCycle)
        );
        assert_eq!(
            manager.start(CYCLE_A_ID, 9),
            Err(ServiceError::ClockMovedBackwards)
        );
    }

    #[test]
    fn health_failure_recovers_only_after_bounded_backoff() {
        let mut manager = ServiceManager::<1>::new();
        manager.register(&RECOVERY).unwrap();
        manager.start(RECOVERY_ID, 1).unwrap();
        RECOVERY.fail_health.store(true, Ordering::Relaxed);

        assert_eq!(
            manager.poll(2),
            Ok(PollReport {
                checked: 1,
                failed: 1,
                recovered: 0,
                last_failure: Some(ServiceFailure {
                    service_id: RECOVERY_ID,
                    error: ServiceError::HealthCheckFailed,
                }),
            })
        );
        assert_eq!(manager.status(RECOVERY_ID).unwrap().retry_at_ms, Some(12));
        assert_eq!(manager.poll(11).unwrap().recovered, 0);
        RECOVERY.fail_health.store(false, Ordering::Relaxed);
        assert_eq!(manager.poll(12).unwrap().recovered, 1);
        assert_eq!(
            manager.status(RECOVERY_ID).unwrap().state,
            ServiceState::Running
        );
    }

    #[test]
    fn dependency_failure_stops_running_dependents_before_recovery() {
        let mut manager = ServiceManager::<2>::new();
        manager.register(&APP).unwrap();
        manager.register(&BASE).unwrap();
        manager.start(APP_ID, 20).unwrap();
        BASE.fail_health.store(true, Ordering::Relaxed);

        let report = manager.poll(21).unwrap();
        BASE.fail_health.store(false, Ordering::Relaxed);
        assert_eq!(report.failed, 1);
        assert_eq!(manager.status(BASE_ID).unwrap().state, ServiceState::Failed);
        assert_eq!(manager.status(APP_ID).unwrap().state, ServiceState::Stopped);
    }

    #[test]
    fn start_automatic_starts_only_automatic_services_and_required_dependencies() {
        let mut manager = ServiceManager::<2>::new();
        manager.register(&APP).unwrap();
        manager.register(&BASE).unwrap();
        assert_eq!(manager.start_automatic(50), Ok(1));
        assert_eq!(
            manager.status(BASE_ID).unwrap().state,
            ServiceState::Running
        );
        assert_eq!(
            manager.status(APP_ID).unwrap().state,
            ServiceState::Registered
        );
    }

    #[test]
    fn critical_service_startup_mode_cannot_be_changed_to_manual() {
        let mut manager = ServiceManager::<1>::new();
        manager.register(&CRITICAL).unwrap();
        assert_eq!(
            manager.set_startup_mode(CRITICAL_ID, StartupMode::Manual),
            Err(ServiceError::CriticalServiceProtected)
        );
        assert_eq!(
            manager.status(CRITICAL_ID).unwrap().startup,
            StartupMode::Automatic
        );
    }
}
