use core::panic::PanicInfo;

use crate::{arch::x86_64, boot, drivers::serial, hardware_runtime, kprintln, memory};
use nepos_kernel::hardware::FramebufferInfo;
use nepos_kernel::services::{
    ConfigKey, ConfigScope, ConfigValue, LogLevel, LogRecord, ManagedService,
    PersistentServicePolicy, PersistentStateError, PersistentSystemState, RestartPolicy,
    ServiceDescriptor, ServiceError, ServiceId, ServiceManager, ServiceStatus, StartupMode,
    MAX_PERSISTED_ACCOUNT_BYTES,
};
use nepos_kernel::{
    security::{
        AccountId, AccountStore, AuthenticatedPrincipal, CredentialWorkspace, HardwareEntropy,
        PasswordBuffer, SecurityError, SessionId, SessionManager, ARGON2_BLOCKS,
        SessionState, ARGON2_WORKSPACE_BYTES,
    },
    settings::{SettingEntry, SettingKey, SettingScope, SettingValue},
    storage::PersistentStoreError,
};
use core::sync::atomic::{AtomicBool, Ordering};

const HARDWARE_SERVICE_ID: ServiceId = ServiceId::new(1).unwrap();
const DESKTOP_SERVICE_ID: ServiceId = ServiceId::new(2).unwrap();
const OPTIONAL_SERVICE_ID: ServiceId = ServiceId::new(3).unwrap();

static HARDWARE_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
    id: HARDWARE_SERVICE_ID,
    name: "hardware-runtime",
    description: "ACPI, PCI, framebuffer, and interrupt hardware reporting",
    startup: StartupMode::Automatic,
    dependencies: &[],
    restart: RestartPolicy::NEVER,
    critical: true,
};

static DESKTOP_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
    id: DESKTOP_SERVICE_ID,
    name: "vienna-desktop",
    description: "Graphical NepOS Vienna desktop shell",
    startup: StartupMode::Automatic,
    dependencies: &[HARDWARE_SERVICE_ID],
    restart: RestartPolicy::NEVER,
    critical: false,
};

static OPTIONAL_DESCRIPTOR: ServiceDescriptor = ServiceDescriptor {
    id: OPTIONAL_SERVICE_ID,
    name: "desktop-extras",
    description: "Optional desktop notifications and diagnostics",
    startup: StartupMode::Automatic,
    dependencies: &[DESKTOP_SERVICE_ID],
    restart: RestartPolicy {
        max_retries: 2,
        initial_delay_ms: 100,
        max_delay_ms: 1000,
    },
    critical: false,
};

struct HardwareRuntimeService;
impl ManagedService for HardwareRuntimeService {
    fn descriptor(&self) -> &'static ServiceDescriptor {
        &HARDWARE_DESCRIPTOR
    }
    fn initialize(&self) -> Result<(), ServiceError> {
        kprintln!("service: initializing hardware-runtime");
        Ok(())
    }
    fn start(&self) -> Result<(), ServiceError> {
        kprintln!("service: starting hardware-runtime");
        Ok(())
    }
    fn stop(&self) -> Result<(), ServiceError> {
        Err(ServiceError::CriticalServiceProtected)
    }
}

struct DesktopRuntimeService;
impl ManagedService for DesktopRuntimeService {
    fn descriptor(&self) -> &'static ServiceDescriptor {
        &DESKTOP_DESCRIPTOR
    }
    fn initialize(&self) -> Result<(), ServiceError> {
        kprintln!("service: initializing vienna-desktop");
        Ok(())
    }
    fn start(&self) -> Result<(), ServiceError> {
        kprintln!("service: starting vienna-desktop");
        Ok(())
    }
    fn stop(&self) -> Result<(), ServiceError> {
        kprintln!("service: vienna-desktop stopped");
        Ok(())
    }
}

struct DesktopExtrasService;
impl ManagedService for DesktopExtrasService {
    fn descriptor(&self) -> &'static ServiceDescriptor {
        &OPTIONAL_DESCRIPTOR
    }
    fn initialize(&self) -> Result<(), ServiceError> {
        kprintln!("service: initializing desktop-extras");
        Ok(())
    }
    fn start(&self) -> Result<(), ServiceError> {
        kprintln!("service: starting desktop-extras");
        Ok(())
    }
    fn stop(&self) -> Result<(), ServiceError> {
        kprintln!("service: desktop-extras stopped");
        Ok(())
    }
}

static mut BOOT_SERVICE_MANAGER: ServiceManager<8> = ServiceManager::new();
static mut PERSISTENT_SYSTEM_STATE: PersistentSystemState = PersistentSystemState::new();
static mut PERSISTENT_STATE_AVAILABLE: bool = false;
static mut PERSISTENT_STATE_WRITABLE: bool = false;
static mut PERSISTENT_ACCOUNT_STORE: AccountStore = AccountStore::new();
static mut ACCOUNT_DATABASE_VALID: bool = true;
static mut ACTIVE_DESKTOP_PRINCIPAL: Option<AuthenticatedPrincipal> = None;
static mut ACTIVE_DESKTOP_SESSION: Option<SessionId> = None;
static mut DESKTOP_SESSIONS: SessionManager = SessionManager::new();

#[repr(align(64))]
struct CredentialMemory([u8; ARGON2_WORKSPACE_BYTES]);

static mut CREDENTIAL_MEMORY: CredentialMemory = CredentialMemory([0; ARGON2_WORKSPACE_BYTES]);
static CREDENTIAL_MEMORY_LOCKED: AtomicBool = AtomicBool::new(false);
static LAST_AUTHENTICATION_TIME_MS: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

const _: () = assert!(ARGON2_WORKSPACE_BYTES == ARGON2_BLOCKS * argon2::Block::SIZE);

pub fn init() -> ! {
    serial::init();
    kprintln!("NepOS Vienna kernel: booting");

    let boot_info = match boot::get() {
        Ok(info) => info,
        Err(error) => panic_message(error),
    };
    kprintln!(
        "initramfs: validated {} entries; read-only",
        boot_info.initramfs.entry_count()
    );
    kprintln!("boot environment: {:?}", boot_info.environment);
    if let Some(response) = boot_info.framebuffer {
        if let Some(framebuffer) = response.framebuffers().next() {
            if let Ok(info) = FramebufferInfo::from_limine(&framebuffer) {
                crate::crash_screen::register_framebuffer(info);
            }
        }
    }
    if x86_64::paging::set_hhdm(boot_info.hhdm.offset()).is_err() {
        panic_message("Limine returned a non-canonical HHDM offset");
    }
    let frames = match memory::physical::init(boot_info.memory_map) {
        Ok(frames) => frames,
        Err(error) => panic_message(error),
    };
    if frames == 0 {
        panic_message("physical allocator found no usable frames");
    }
    nepos_kernel::memory::heap::init();
    x86_64::gdt::init();
    x86_64::idt::init();
    if x86_64::irq::init_pic().is_err() {
        panic_message("legacy PIC initialization failed");
    }
    let cpu = x86_64::cpu::init();
    kprintln!(
        "CPU: {} family {} model {} stepping {}",
        cpu.vendor.as_str(),
        cpu.family,
        cpu.model,
        cpu.stepping
    );
    if let Some(brand) = cpu.brand_name() {
        kprintln!("CPU brand: {}", brand);
    }
    match cpu.physical_cores {
        Some(cores) => kprintln!(
            "CPU topology: {} logical processors, {} physical cores",
            cpu.logical_processors,
            cores
        ),
        None => kprintln!(
            "CPU topology: {} logical processors",
            cpu.logical_processors
        ),
    }
    kprintln!(
        "CPU features: APIC={} x2APIC={} MSR={} SSE2={} NX={} long-mode={}",
        cpu.features.apic,
        cpu.features.x2apic,
        cpu.features.msr,
        cpu.features.sse2,
        cpu.features.nx,
        cpu.features.long_mode
    );
    init_apic_runtime(&boot_info, cpu.features.apic);
    kprintln!("memory: {} usable frames", frames);
    kprintln!("GDT and IDT initialized; kernel startup complete");
    hardware_runtime::report(&boot_info);
    init_boot_services();
    if let Some(response) = boot_info.framebuffer {
        if let Some(framebuffer) = response.framebuffers().next() {
            match FramebufferInfo::from_limine(&framebuffer) {
                Ok(info) => crate::desktop_runtime::run(info),
                Err(error) => {
                    kprintln!("desktop: invalid framebuffer metadata: {:?}", error);
                    fatal("invalid boot framebuffer metadata");
                }
            }
        }
    }
    kprintln!("desktop: no supported boot framebuffer; interactive shell unavailable");
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::BootFailure, None, None)
}

pub fn panic(_info: &PanicInfo<'_>) -> ! {
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::KernelPanic, None, None)
}

pub fn fatal(_message: &str) -> ! {
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::KernelFailure, None, None)
}

pub fn fatal_exception(vector: u64, error_code: u64, instruction_pointer: u64) -> ! {
    crate::crash_screen::stop(
        nepos_kernel::crash::CrashKind::from_exception(vector),
        Some(instruction_pointer),
        Some(error_code),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn kernel_unhandled_interrupt() -> ! {
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::CpuException, None, None)
}

fn panic_message(message: &'static str) -> ! {
    kprintln!("boot failure: {}", message);
    crate::crash_screen::stop(nepos_kernel::crash::CrashKind::BootFailure, None, None)
}

struct MappedAcpiReader;

impl nepos_kernel::acpi::PhysicalReader for MappedAcpiReader {
    fn read_physical(&self, physical_address: u64, length: usize) -> Option<&[u8]> {
        if length == 0 {
            return None;
        }
        let pointer = x86_64::paging::map_mmio(physical_address, length).ok()? as *const u8;
        // SAFETY: map_mmio mapped exactly this physical range as a unique volatile window.
        Some(unsafe { core::slice::from_raw_parts(pointer, length) })
    }
}

fn init_apic_runtime(boot_info: &crate::boot::BootInfo<'_>, cpu_apic: bool) {
    if !cpu_apic {
        kprintln!("APIC: disabled by CPUID; PIC fallback remains");
        enable_pic_fallback();
        return;
    }
    let Some(response) = boot_info.rsdp else {
        kprintln!("APIC: unavailable; ACPI RSDP missing; PIC fallback remains");
        enable_pic_fallback();
        return;
    };
    let hhdm_offset = boot_info.hhdm.offset();
    let rsdp_virtual = response.address() as u64;
    kprintln!(
        "APIC: RSDP response=0x{:x} HHDM=0x{:x}",
        rsdp_virtual,
        hhdm_offset
    );
    let rsdp_physical = if rsdp_virtual >= hhdm_offset {
        rsdp_virtual - hhdm_offset
    } else {
        rsdp_virtual
    };
    let reader = MappedAcpiReader;
    let Ok(acpi) = nepos_kernel::acpi::discover(rsdp_physical, &reader) else {
        kprintln!("APIC: unavailable; ACPI discovery failed; PIC fallback remains");
        enable_pic_fallback();
        return;
    };
    let Ok(Some(table)) = nepos_kernel::acpi::find_table(&acpi, &reader, *b"APIC") else {
        kprintln!("APIC: unavailable; MADT missing; PIC fallback remains");
        enable_pic_fallback();
        return;
    };
    let Ok(madt) = nepos_kernel::acpi::parse_madt(&table) else {
        kprintln!("APIC: unavailable; MADT rejected; PIC fallback remains");
        enable_pic_fallback();
        return;
    };
    let Some(io_apic_address) = madt.io_apic_address else {
        kprintln!("APIC: unavailable; MADT has no I/O APIC; PIC fallback remains");
        enable_pic_fallback();
        return;
    };
    let gsi = madt.irq0_override_gsi.unwrap_or(2);
    match x86_64::apic::init(hhdm_offset, madt.local_apic_address, io_apic_address, gsi) {
        Ok(()) => {
            if let Err(error) = x86_64::irq::register(0, x86_64::irq::pit_irq_handler) {
                kprintln!("APIC: PIT handler registration failed: {:?}", error);
            } else {
                kprintln!("APIC: PIT handler registered on vector 32");
            }
            let keyboard = x86_64::irq::register(1, x86_64::irq::keyboard_irq_handler);
            let mouse = x86_64::irq::register(12, x86_64::irq::mouse_irq_handler);
            kprintln!(
                "APIC: keyboard IRQ1={} mouse IRQ12={}",
                keyboard.is_ok(),
                mouse.is_ok()
            );
            if let Err(error) = x86_64::irq::enable_interrupts() {
                kprintln!("APIC: local interrupt enable failed: {:?}", error);
            } else {
                kprintln!("APIC: interrupts enabled");
            }
        }
        Err(error) => {
            kprintln!(
                "APIC: initialization failed: {:?}; PIC fallback remains",
                error
            );
            enable_pic_fallback();
        }
    }
}

fn enable_pic_fallback() {
    if let Err(error) = x86_64::irq::enable_interrupts() {
        kprintln!("PIC: interrupt enable failed: {:?}", error);
    } else {
        kprintln!("PIC: compatibility interrupts enabled with masked source routing");
    }
}

fn init_boot_services() {
    // SAFETY: service registration and startup occur once on the BSP before the desktop loop.
    unsafe {
        let manager = core::ptr::addr_of_mut!(BOOT_SERVICE_MANAGER);
        if let Err(error) = (&mut *manager).register(&HardwareRuntimeService) {
            kprintln!("service: hardware-runtime registration failed: {:?}", error);
        }
        if let Err(error) = (&mut *manager).register(&DesktopRuntimeService) {
            kprintln!("service: vienna-desktop registration failed: {:?}", error);
        }
        if let Err(error) = (&mut *manager).register(&DesktopExtrasService) {
            kprintln!("service: desktop-extras registration failed: {:?}", error);
        }
        load_persistent_system_state();
        let test_mode = hardware_runtime::persistent_test_mode();
        if test_mode == Some(true) {
            let state = &mut *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE);
            let policy = PersistentServicePolicy {
                id: OPTIONAL_SERVICE_ID,
                startup: StartupMode::Manual,
                enabled: true,
            };
            if state.set_service_policy(policy).is_err()
                || state
                    .set_config(
                        ConfigScope::System,
                        ConfigKey::new("phase7.probe").unwrap(),
                        ConfigValue::text("persisted").unwrap(),
                    )
                    .is_err()
            {
                kprintln!("Phase 7 test: could not construct persistent test state");
                hardware_runtime::finish_persistent_test(false);
            }
            append_persistent_log(
                LogLevel::Info,
                "phase7",
                "persistent configuration and service policy written",
            );
            if state.begin_boot().is_err() {
                kprintln!("Phase 7 test: could not advance persistent boot counter");
                hardware_runtime::finish_persistent_test(false);
            }
            if persist_system_state().is_err() {
                kprintln!("Phase 7 test: persistent write failed");
                hardware_runtime::finish_persistent_test(false);
            }
            let desktop_setting = SettingEntry {
                scope: SettingScope::User,
                key: SettingKey::TextScale,
                value: SettingValue::Unsigned(110),
            };
            if persist_desktop_settings(&[Some(desktop_setting), None, None, None]).is_err() {
                kprintln!("Phase 7 test: desktop preference write failed");
                hardware_runtime::finish_persistent_test(false);
            }
        } else if test_mode.is_none() {
            prepare_normal_boot_state();
        }
        if let Err(error) = apply_persistent_service_policies(&mut *manager) {
            kprintln!(
                "service: persisted startup configuration rejected: {:?}",
                error
            );
            if test_mode.is_none() {
                *core::ptr::addr_of_mut!(PERSISTENT_STATE_WRITABLE) = false;
            }
        }
        match (&mut *manager).start_automatic(0) {
            Ok(started) => {
                kprintln!("service: startup complete; {} services running", started);
                append_persistent_log(LogLevel::Info, "service", "boot service startup completed");
            }
            Err(error) => {
                kprintln!("service: critical startup failure: {:?}", error);
                append_persistent_log(
                    LogLevel::Critical,
                    "service",
                    "critical service startup failed",
                );
            }
        }
        for status in (&*manager).statuses() {
            kprintln!(
                "service status: {} state={:?} startup={:?} critical={} error={:?}",
                status.name,
                status.state,
                status.startup,
                status.critical,
                status.last_error
            );
        }
        if test_mode == Some(false) {
            let previous_boot_incomplete =
                !(&*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE)).previous_boot_complete();
            if previous_boot_incomplete {
                kprintln!("recovery: previous incomplete boot marker restored from disk");
                append_persistent_log(
                    LogLevel::Critical,
                    "recovery",
                    "previous boot did not reach desktop startup",
                );
            }
            let state = &*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE);
            let restored_policy = state.service_policy(OPTIONAL_SERVICE_ID);
            let status = (&*manager).status(OPTIONAL_SERVICE_ID);
            let config = state.config(ConfigScope::System, ConfigKey::new("phase7.probe").unwrap());
            let log_restored = state.logs().any(|record| {
                record.source.as_str() == "phase7"
                    && record.message.as_str()
                        == "persistent configuration and service policy written"
            });
            let desktop_setting_restored = load_desktop_settings().iter().flatten().any(|entry| {
                entry.key == SettingKey::TextScale
                    && entry.scope == SettingScope::User
                    && entry.value == SettingValue::Unsigned(110)
            });
            let passed = previous_boot_incomplete
                && restored_policy
                    .is_some_and(|policy| policy.startup == StartupMode::Manual && policy.enabled)
                && status.is_some_and(|status| {
                    status.startup == StartupMode::Manual
                        && status.state != nepos_kernel::services::ServiceState::Running
                })
                && matches!(config, Some(ConfigValue::Text(text)) if text.as_str() == "persisted")
                && log_restored
                && desktop_setting_restored;
            kprintln!(
                "Phase 7 test: prior-boot-recovery={}, service policy={}, configuration={}, log={}, desktop setting={}",
                previous_boot_incomplete,
                restored_policy.is_some(),
                config.is_some(),
                log_restored,
                desktop_setting_restored
            );
            hardware_runtime::finish_persistent_test(passed);
        }
        if test_mode == Some(true) {
            hardware_runtime::finish_persistent_test(true);
        }
        if test_mode.is_none() && persist_system_state().is_err() {
            kprintln!("storage: failed to persist boot service diagnostics");
        }
    }
}

fn load_persistent_system_state() {
    // SAFETY: Boot state loads once after hardware discovery on the BSP.
    unsafe {
        let available = hardware_runtime::persistent_volume_available();
        *core::ptr::addr_of_mut!(PERSISTENT_STATE_AVAILABLE) = available;
        *core::ptr::addr_of_mut!(PERSISTENT_STATE_WRITABLE) = available;
        *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE) = PersistentSystemState::new();
        *core::ptr::addr_of_mut!(PERSISTENT_ACCOUNT_STORE) = AccountStore::new();
        *core::ptr::addr_of_mut!(ACCOUNT_DATABASE_VALID) = true;
        *core::ptr::addr_of_mut!(ACTIVE_DESKTOP_PRINCIPAL) = None;
        *core::ptr::addr_of_mut!(ACTIVE_DESKTOP_SESSION) = None;
        if !available {
            return;
        }
        let mut bytes = [0u8; nepos_kernel::storage::MAX_PERSISTENT_PAYLOAD];
        match hardware_runtime::load_persistent_state(&mut bytes) {
            Ok(None) => {}
            Ok(Some((_generation, length))) => {
                match PersistentSystemState::decode(&bytes[..length]) {
                    Ok(state) => {
                        if !state.account_data().is_empty() {
                            match AccountStore::decode_persistent(state.account_data()) {
                                Ok(accounts) => {
                                    *core::ptr::addr_of_mut!(PERSISTENT_ACCOUNT_STORE) = accounts;
                                }
                                Err(error) => {
                                    *core::ptr::addr_of_mut!(ACCOUNT_DATABASE_VALID) = false;
                                    *core::ptr::addr_of_mut!(PERSISTENT_STATE_WRITABLE) = false;
                                    kprintln!("security: persistent account database rejected: {:?}", error);
                                }
                            }
                        }
                        *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE) = state;
                        for record in state.logs() {
                            kprintln!(
                                "persistent log: seq={} {:?} {}: {}",
                                record.sequence,
                                record.level,
                                record.source.as_str(),
                                record.message.as_str()
                            );
                        }
                    }
                    Err(error) => {
                        *core::ptr::addr_of_mut!(PERSISTENT_STATE_WRITABLE) = false;
                        *core::ptr::addr_of_mut!(ACCOUNT_DATABASE_VALID) = false;
                        kprintln!("storage: persistent system state rejected: {:?}", error);
                    }
                }
            }
            Err(error) => {
                *core::ptr::addr_of_mut!(PERSISTENT_STATE_WRITABLE) = false;
                *core::ptr::addr_of_mut!(ACCOUNT_DATABASE_VALID) = false;
                kprintln!("storage: persistent system state load failed: {:?}", error);
            }
        }
    }
}

fn prepare_normal_boot_state() {
    // SAFETY: Boot state mutation is serialized on the BSP before service startup.
    unsafe {
        let state = &mut *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE);
        if !state.previous_boot_complete() {
            kprintln!("recovery: previous boot did not reach desktop startup");
            append_persistent_log(
                LogLevel::Critical,
                "recovery",
                "previous boot did not reach desktop startup",
            );
        }
        if let Err(error) = state.begin_boot() {
            *core::ptr::addr_of_mut!(PERSISTENT_STATE_WRITABLE) = false;
            kprintln!("recovery: boot counter could not advance: {:?}", error);
        }
        append_persistent_log(
            LogLevel::Info,
            "boot",
            "boot service initialization started",
        );
        if persist_system_state().is_err() {
            kprintln!("storage: failed to persist boot attempt marker");
        }
    }
}

fn apply_persistent_service_policies(
    manager: &mut ServiceManager<8>,
) -> Result<(), PersistentStateError> {
    // SAFETY: State is immutable for this validation and update pass.
    let state = unsafe { &*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE) };
    for policy in state.services() {
        let status = manager
            .status(policy.id)
            .ok_or(PersistentStateError::InvalidValue)?;
        if !policy.enabled || status.critical && policy.startup != StartupMode::Automatic {
            return Err(PersistentStateError::InvalidValue);
        }
    }
    for policy in state.services() {
        manager
            .set_startup_mode(policy.id, policy.startup)
            .map_err(|_| PersistentStateError::InvalidValue)?;
    }
    Ok(())
}

fn append_persistent_log(level: LogLevel, source: &str, message: &str) {
    // SAFETY: Persistent log updates run on the BSP outside interrupt context.
    unsafe {
        let state = &mut *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE);
        let sequence = state
            .logs()
            .last()
            .map_or(1, |record| record.sequence.saturating_add(1));
        let (Ok(source), Ok(message)) = (
            nepos_kernel::services::BoundedText::new(source),
            nepos_kernel::services::BoundedText::new(message),
        ) else {
            kprintln!("diagnostics: rejected invalid persistent log text");
            return;
        };
        state.append_log(LogRecord {
            sequence,
            timestamp_ms: None,
            level,
            source,
            message,
        });
    }
}

fn persist_system_state() -> Result<u64, PersistentStoreError> {
    // SAFETY: Persistence is called on the BSP outside interrupt context.
    unsafe { persist_state_value(&*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE)) }
}

pub fn service_statuses() -> [Option<ServiceStatus>; 32] {
    // SAFETY: the desktop and BSP share one kernel-mode service manager; the desktop loop
    // performs bounded snapshots without interrupt context or allocation.
    unsafe {
        let manager = core::ptr::addr_of!(BOOT_SERVICE_MANAGER);
        let mut statuses = [None; 32];
        for (index, status) in (&*manager).statuses().take(32).enumerate() {
            statuses[index] = Some(status);
        }
        statuses
    }
}

pub fn persistent_log_records() -> [Option<LogRecord>; nepos_kernel::services::MAX_PERSISTED_LOGS] {
    // SAFETY: The desktop obtains a bounded snapshot on the BSP; persistent state mutates only
    // from the same desktop/service execution path.
    unsafe {
        let state = &*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE);
        let mut records = [None; nepos_kernel::services::MAX_PERSISTED_LOGS];
        for (index, record) in state.logs().enumerate() {
            records[index] = Some(record);
        }
        records
    }
}

pub fn persistent_storage_snapshot() -> (
    bool,
    bool,
    Option<u64>,
    Option<(u64, bool)>,
    [Option<nepos_kernel::storage::RegisteredBlockDevice>; 8],
) {
    let devices = hardware_runtime::registered_block_devices();
    // SAFETY: Persistent state and mounted-volume metadata are copied on the BSP.
    unsafe {
        (
            *core::ptr::addr_of!(PERSISTENT_STATE_AVAILABLE),
            *core::ptr::addr_of!(PERSISTENT_STATE_WRITABLE),
            hardware_runtime::system_volume_partition_lba(),
            (*core::ptr::addr_of!(PERSISTENT_STATE_AVAILABLE)).then(|| {
                let state = &*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE);
                (state.boot_count(), state.previous_boot_complete())
            }),
            devices,
        )
    }
}

pub fn desktop_account_count() -> usize {
    // SAFETY: Account changes and authentication run serially on the BSP desktop path.
    unsafe { (&*core::ptr::addr_of!(PERSISTENT_ACCOUNT_STORE)).len() }
}

pub fn desktop_account_database_valid() -> bool {
    // SAFETY: The flag is set during boot loading and only updated by enrollment.
    unsafe { *core::ptr::addr_of!(ACCOUNT_DATABASE_VALID) }
}

pub fn active_desktop_account() -> Option<AccountId> {
    // SAFETY: Identity is returned only while the active authenticated session remains valid.
    unsafe {
        let principal = (*core::ptr::addr_of!(ACTIVE_DESKTOP_PRINCIPAL))?;
        let session = (*core::ptr::addr_of!(ACTIVE_DESKTOP_SESSION))?;
        let accounts = &*core::ptr::addr_of!(PERSISTENT_ACCOUNT_STORE);
        let session_status = (&*core::ptr::addr_of!(DESKTOP_SESSIONS)).summary(session)?;
        (session_status.state == SessionState::Active
            && accounts
                .authorize(&principal, nepos_kernel::security::Capability::UseDesktop)
                .is_ok())
        .then_some(principal.account_id())
    }
}

pub fn authenticate_desktop_user(
    username: &str,
    password: &[u8],
) -> Result<AccountId, SecurityError> {
    if !desktop_account_database_valid() {
        return Err(SecurityError::InvalidPersistentData);
    }
    let password =
        PasswordBuffer::from_bytes(password).ok_or(SecurityError::InvalidPassword)?;
    let now_ms = authentication_time_ms();
    let principal = with_credential_workspace(|workspace| {
        // SAFETY: Authentication mutates bounded attempt counters on the BSP desktop path.
        unsafe {
            (&mut *core::ptr::addr_of_mut!(PERSISTENT_ACCOUNT_STORE))
                .authenticate(username, password, now_ms, workspace)
        }
    })??;
    activate_desktop_principal(principal, now_ms)
}

pub fn enroll_first_desktop_admin(
    username: &str,
    password: &[u8],
    confirmation: &[u8],
) -> Result<AccountId, SecurityError> {
    if password != confirmation {
        return Err(SecurityError::InvalidPassword);
    }
    if !desktop_account_database_valid() {
        return Err(SecurityError::InvalidPersistentData);
    }
    // SAFETY: These flags are initialized before the desktop is started.
    if !unsafe { *core::ptr::addr_of!(PERSISTENT_STATE_AVAILABLE) }
        || !unsafe { *core::ptr::addr_of!(PERSISTENT_STATE_WRITABLE) }
        || desktop_account_count() != 0
    {
        return Err(SecurityError::BootstrapUnavailable);
    }
    let enrollment_password =
        PasswordBuffer::from_bytes(password).ok_or(SecurityError::InvalidPassword)?;
    let authentication_password =
        PasswordBuffer::from_bytes(password).ok_or(SecurityError::InvalidPassword)?;
    let now_ms = authentication_time_ms();
    let (id, principal) = with_credential_workspace(|workspace| {
        let mut entropy = HardwareEntropy;
        // SAFETY: Enrollment is available only while the persistent account store is empty.
        unsafe {
            let accounts = &mut *core::ptr::addr_of_mut!(PERSISTENT_ACCOUNT_STORE);
            let id = accounts.provision_first_admin(
                username,
                username,
                enrollment_password,
                &mut entropy,
                workspace,
            )?;
            let principal =
                accounts.authenticate(username, authentication_password, now_ms, workspace)?;
            Ok::<_, SecurityError>((id, principal))
        }
    })??;
    if let Err(error) = persist_account_store() {
        // Do not expose an account in memory that could not be restored after reboot.
        unsafe {
            *core::ptr::addr_of_mut!(PERSISTENT_ACCOUNT_STORE) = AccountStore::new();
        }
        return Err(error);
    }
    activate_desktop_principal(principal, now_ms).map(|_| id)
}

fn activate_desktop_principal(
    principal: AuthenticatedPrincipal,
    now_ms: u64,
) -> Result<AccountId, SecurityError> {
    // SAFETY: The session manager and current principal are mutated only by the BSP desktop path.
    unsafe {
        let accounts = &*core::ptr::addr_of!(PERSISTENT_ACCOUNT_STORE);
        let session_manager = &mut *core::ptr::addr_of_mut!(DESKTOP_SESSIONS);
        let session = session_manager.create(accounts, &principal, now_ms)?;
        *core::ptr::addr_of_mut!(ACTIVE_DESKTOP_SESSION) = Some(session);
        *core::ptr::addr_of_mut!(ACTIVE_DESKTOP_PRINCIPAL) = Some(principal);
    }
    Ok(principal.account_id())
}

fn persist_account_store() -> Result<(), SecurityError> {
    let mut account_data = [0u8; MAX_PERSISTED_ACCOUNT_BYTES];
    let length = unsafe {
        (&*core::ptr::addr_of!(PERSISTENT_ACCOUNT_STORE))
            .encode_persistent(&mut account_data)?
    };
    let mut updated = unsafe { *core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE) };
    updated
        .set_account_data(&account_data[..length])
        .map_err(|_| SecurityError::PersistentCapacityExceeded)?;
    persist_state_value(&updated).map_err(|_| SecurityError::StorageUnavailable)?;
    unsafe {
        *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE) = updated;
    }
    Ok(())
}

fn authentication_time_ms() -> u64 {
    let pit_time = crate::arch::x86_64::apic::pit_count().saturating_mul(10);
    let mut last = LAST_AUTHENTICATION_TIME_MS.load(Ordering::Relaxed);
    loop {
        let now = pit_time.max(last.saturating_add(1));
        match LAST_AUTHENTICATION_TIME_MS.compare_exchange_weak(
            last,
            now,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return now,
            Err(current) => last = current,
        }
    }
}

struct CredentialMemoryGuard;

impl CredentialMemoryGuard {
    fn acquire() -> Self {
        while CREDENTIAL_MEMORY_LOCKED
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        Self
    }
}

impl Drop for CredentialMemoryGuard {
    fn drop(&mut self) {
        CREDENTIAL_MEMORY_LOCKED.store(false, Ordering::Release);
    }
}

fn with_credential_workspace<T>(
    operation: impl FnOnce(&mut CredentialWorkspace<'_>) -> T,
) -> Result<T, SecurityError> {
    let _guard = CredentialMemoryGuard::acquire();
    // SAFETY: The guard provides exclusive access to aligned static scratch memory. The
    // CredentialWorkspace clears it before and after the caller's Argon2 operation.
    let blocks = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(CREDENTIAL_MEMORY.0)
                .cast::<argon2::Block>(),
            ARGON2_BLOCKS,
        )
    };
    let mut workspace = CredentialWorkspace::new(blocks)?;
    Ok(operation(&mut workspace))
}

pub fn load_desktop_settings() -> [Option<SettingEntry>; 4] {
    active_desktop_account().map_or([None; 4], load_desktop_settings_for)
}

pub fn load_desktop_settings_for(account_id: AccountId) -> [Option<SettingEntry>; 4] {
    let scope = ConfigScope::User(account_id);
    let settings = [
        (SettingKey::FontFamily, "desktop.font_family"),
        (SettingKey::TextScale, "desktop.text_scale"),
        (SettingKey::FontWeight, "desktop.font_weight"),
        (SettingKey::FeedbackEnabled, "desktop.feedback_enabled"),
    ];
    // SAFETY: Persistent state is immutable during the bounded desktop startup snapshot.
    let state = unsafe { &*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE) };
    core::array::from_fn(|index| {
        let (setting_key, persistent_key) = settings[index];
        let config_key = ConfigKey::new(persistent_key).ok()?;
        let value = match (state.config(scope, config_key), setting_key) {
            (Some(ConfigValue::Unsigned(value)), SettingKey::FontFamily) => {
                let value = u32::try_from(value).ok()?;
                (value <= 2).then_some(SettingValue::Unsigned(value))?
            }
            (Some(ConfigValue::Unsigned(value)), SettingKey::TextScale) => {
                let value = u32::try_from(value).ok()?;
                ((80..=120).contains(&value)).then_some(SettingValue::Unsigned(value))?
            }
            (Some(ConfigValue::Unsigned(value)), SettingKey::FontWeight) => {
                let value = u32::try_from(value).ok()?;
                matches!(value, 400 | 500 | 600 | 700).then_some(SettingValue::Unsigned(value))?
            }
            (Some(ConfigValue::Boolean(value)), SettingKey::FeedbackEnabled) => {
                SettingValue::Boolean(value)
            }
            _ => return None,
        };
        Some(SettingEntry {
            scope: SettingScope::User,
            key: setting_key,
            value,
        })
    })
}

pub fn persist_desktop_settings(
    entries: &[Option<SettingEntry>; 4],
) -> Result<u64, PersistentStoreError> {
    active_desktop_account()
        .ok_or(PersistentStoreError::InvalidPayload)
        .and_then(|account_id| persist_desktop_settings_for(account_id, entries))
}

pub fn persist_desktop_settings_for(
    account_id: AccountId,
    entries: &[Option<SettingEntry>; 4],
) -> Result<u64, PersistentStoreError> {
    let scope = ConfigScope::User(account_id);
    let state = unsafe { &*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE) };
    let mut updated = *state;
    for key in [
        "desktop.font_family",
        "desktop.text_scale",
        "desktop.font_weight",
        "desktop.feedback_enabled",
    ] {
        let key = ConfigKey::new(key).map_err(|_| PersistentStoreError::InvalidPayload)?;
        updated.remove_config(scope, key);
    }
    for entry in entries.iter().flatten() {
        if entry.scope != SettingScope::User {
            continue;
        }
        let (key, value) = match (entry.key, entry.value) {
            (SettingKey::FontFamily, SettingValue::Unsigned(value)) => (
                "desktop.font_family",
                ConfigValue::Unsigned(u64::from(value)),
            ),
            (SettingKey::TextScale, SettingValue::Unsigned(value)) => (
                "desktop.text_scale",
                ConfigValue::Unsigned(u64::from(value)),
            ),
            (SettingKey::FontWeight, SettingValue::Unsigned(value)) => (
                "desktop.font_weight",
                ConfigValue::Unsigned(u64::from(value)),
            ),
            (SettingKey::FeedbackEnabled, SettingValue::Boolean(value)) => {
                ("desktop.feedback_enabled", ConfigValue::Boolean(value))
            }
            _ => continue,
        };
        let key = ConfigKey::new(key).map_err(|_| PersistentStoreError::InvalidPayload)?;
        updated
            .set_config(scope, key, value)
            .map_err(|_| PersistentStoreError::InvalidPayload)?;
    }
    let generation = persist_state_value(&updated)?;
    unsafe {
        *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE) = updated;
    }
    Ok(generation)
}

pub fn service_action(id: ServiceId, action: &'static str) -> Result<(), ServiceError> {
    // SAFETY: administrative service calls happen from the kernel desktop loop.
    unsafe {
        let manager = core::ptr::addr_of_mut!(BOOT_SERVICE_MANAGER);
        let result = match action {
            "start" => (&mut *manager).start(id, 0),
            "stop" => (&mut *manager).stop(id),
            "restart" => (&mut *manager).restart(id, 0),
            "refresh" => Ok(()),
            "startup" => {
                let status = (&*manager)
                    .status(id)
                    .ok_or(ServiceError::ServiceNotFound)?;
                let startup = match status.startup {
                    StartupMode::Automatic => StartupMode::Manual,
                    StartupMode::Manual => StartupMode::Automatic,
                };
                if status.critical && startup != StartupMode::Automatic {
                    return Err(ServiceError::CriticalServiceProtected);
                }
                let state = &*core::ptr::addr_of!(PERSISTENT_SYSTEM_STATE);
                let mut updated_state = *state;
                updated_state
                    .set_service_policy(PersistentServicePolicy {
                        id,
                        startup,
                        enabled: true,
                    })
                    .map_err(|_| ServiceError::InvalidState)?;
                persist_state_value(&updated_state).map_err(|error| {
                    kprintln!("service: startup policy persistence failed: {:?}", error);
                    ServiceError::InvalidState
                })?;
                (&mut *manager).set_startup_mode(id, startup)?;
                *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE) = updated_state;
                kprintln!(
                    "service: {} startup policy set to {:?}",
                    status.name,
                    startup
                );
                Ok(())
            }
            _ => Err(ServiceError::InvalidState),
        };
        if action != "refresh" && action != "startup" {
            match result {
                Ok(()) => append_persistent_log(
                    LogLevel::Info,
                    "service",
                    "service lifecycle operation completed",
                ),
                Err(_) => append_persistent_log(
                    LogLevel::Error,
                    "service",
                    "service lifecycle operation failed",
                ),
            }
            if persist_system_state().is_err() {
                kprintln!("diagnostics: service lifecycle event could not be persisted");
            }
        }
        result
    }
}

pub fn mark_desktop_started() {
    // SAFETY: The desktop calls this once after input and the first frame are ready.
    unsafe {
        if !*core::ptr::addr_of!(PERSISTENT_STATE_AVAILABLE)
            || !*core::ptr::addr_of!(PERSISTENT_STATE_WRITABLE)
        {
            return;
        }
        let state = &mut *core::ptr::addr_of_mut!(PERSISTENT_SYSTEM_STATE);
        state.mark_boot_complete();
        append_persistent_log(LogLevel::Info, "boot", "desktop startup completed");
        match persist_system_state() {
            Ok(generation) => kprintln!(
                "storage: desktop boot-complete marker committed at generation {}",
                generation
            ),
            Err(error) => kprintln!(
                "storage: failed to persist desktop boot-complete marker: {:?}",
                error
            ),
        }
    }
}

fn persist_state_value(state: &PersistentSystemState) -> Result<u64, PersistentStoreError> {
    // SAFETY: Persistent writes are serialized on the BSP outside interrupt context.
    unsafe {
        if !*core::ptr::addr_of!(PERSISTENT_STATE_AVAILABLE)
            || !*core::ptr::addr_of!(PERSISTENT_STATE_WRITABLE)
        {
            return Err(PersistentStoreError::VolumeUnavailable);
        }
        let mut bytes = [0u8; nepos_kernel::storage::MAX_PERSISTENT_PAYLOAD];
        let length = state
            .encode(&mut bytes)
            .map_err(|_| PersistentStoreError::InvalidPayload)?;
        match hardware_runtime::save_persistent_state(&bytes[..length]) {
            Ok(generation) => Ok(generation),
            Err(error) => {
                *core::ptr::addr_of_mut!(PERSISTENT_STATE_WRITABLE) = false;
                Err(error)
            }
        }
    }
}
