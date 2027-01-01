use core::ptr::NonNull;

use crate::pci::{PciAddress, PciDevice};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceKind {
    IoPort,
    Mmio,
    Interrupt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resource {
    kind: ResourceKind,
    start: u64,
    length: u64,
}

impl Resource {
    pub fn new(kind: ResourceKind, start: u64, length: u64) -> Result<Self, HalError> {
        if length == 0 || start.checked_add(length).is_none() {
            return Err(HalError::InvalidResource);
        }
        Ok(Self {
            kind,
            start,
            length,
        })
    }

    pub const fn end_exclusive(&self) -> u64 {
        self.start + self.length
    }

    pub const fn kind(&self) -> ResourceKind {
        self.kind
    }

    pub const fn start(&self) -> u64 {
        self.start
    }

    pub const fn length(&self) -> u64 {
        self.length
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HalError {
    InvalidResource,
    InvalidMmioRange,
    UnalignedMmioAccess,
    ResourceConflict,
    ResourceTableFull,
    ResourceNotReserved,
    DriverRegistryFull,
    DuplicateDriver,
    DeviceAlreadyBound,
    DeviceNotBound,
    DriverInitializationFailed(&'static str),
    DriverShutdownFailed(&'static str),
}

pub struct MmioWindow {
    base: NonNull<u8>,
    length: usize,
}

impl MmioWindow {
    /// # Safety
    /// `base..base+length` must be a live, mapped MMIO range owned by the caller.
    pub unsafe fn from_mapped(base: *mut u8, length: usize) -> Result<Self, HalError> {
        let base = NonNull::new(base).ok_or(HalError::InvalidMmioRange)?;
        if length < core::mem::size_of::<u32>()
            || (base.as_ptr() as usize) % core::mem::align_of::<u32>() != 0
        {
            return Err(HalError::InvalidMmioRange);
        }
        (base.as_ptr() as usize)
            .checked_add(length)
            .ok_or(HalError::InvalidMmioRange)?;
        Ok(Self { base, length })
    }

    pub fn read_u32(&self, offset: usize) -> Result<u32, HalError> {
        let pointer = self.access_pointer(offset, core::mem::size_of::<u32>(), 4)?;
        // SAFETY: Construction requires a mapped device range and access_pointer checks bounds
        // and alignment. Volatile access is required for device registers.
        Ok(unsafe { core::ptr::read_volatile(pointer.cast::<u32>()) })
    }

    pub fn read_u64(&self, offset: usize) -> Result<u64, HalError> {
        let pointer = self.access_pointer(offset, core::mem::size_of::<u64>(), 8)?;
        // SAFETY: Construction requires an aligned, live MMIO range.
        Ok(unsafe { core::ptr::read_volatile(pointer.cast::<u64>()) })
    }

    pub fn read_u16(&self, offset: usize) -> Result<u16, HalError> {
        let pointer = self.access_pointer(offset, core::mem::size_of::<u16>(), 2)?;
        // SAFETY: The checked range is aligned and volatile access is required for device registers.
        Ok(unsafe { core::ptr::read_volatile(pointer.cast::<u16>()) })
    }

    pub fn read_u8(&self, offset: usize) -> Result<u8, HalError> {
        let pointer = self.access_pointer(offset, core::mem::size_of::<u8>(), 1)?;
        // SAFETY: The checked range is inside the mapped MMIO window.
        Ok(unsafe { core::ptr::read_volatile(pointer) })
    }

    pub const fn length(&self) -> usize {
        self.length
    }

    pub const fn as_ptr(&self) -> *mut u8 {
        self.base.as_ptr()
    }

    pub fn write_u32(&mut self, offset: usize, value: u32) -> Result<(), HalError> {
        let pointer = self.access_pointer(offset, core::mem::size_of::<u32>(), 4)?;
        // SAFETY: Construction requires a mapped device range and access_pointer checks bounds
        // and alignment. Volatile access is required for device registers.
        unsafe { core::ptr::write_volatile(pointer.cast::<u32>(), value) };
        Ok(())
    }

    pub fn write_u64(&mut self, offset: usize, value: u64) -> Result<(), HalError> {
        let pointer = self.access_pointer(offset, core::mem::size_of::<u64>(), 8)?;
        // SAFETY: Construction requires an aligned, live MMIO range.
        unsafe { core::ptr::write_volatile(pointer.cast::<u64>(), value) };
        Ok(())
    }

    pub fn write_u16(&mut self, offset: usize, value: u16) -> Result<(), HalError> {
        let pointer = self.access_pointer(offset, core::mem::size_of::<u16>(), 2)?;
        // SAFETY: The checked range is aligned and volatile access is required for device registers.
        unsafe { core::ptr::write_volatile(pointer.cast::<u16>(), value) };
        Ok(())
    }

    pub fn write_u8(&mut self, offset: usize, value: u8) -> Result<(), HalError> {
        let pointer = self.access_pointer(offset, core::mem::size_of::<u8>(), 1)?;
        // SAFETY: The checked range is inside the mapped MMIO window.
        unsafe { core::ptr::write_volatile(pointer, value) };
        Ok(())
    }

    fn access_pointer(
        &self,
        offset: usize,
        width: usize,
        alignment: usize,
    ) -> Result<*mut u8, HalError> {
        if offset % alignment != 0 {
            return Err(HalError::UnalignedMmioAccess);
        }
        let end = offset
            .checked_add(width)
            .ok_or(HalError::InvalidMmioRange)?;
        if end > self.length {
            return Err(HalError::InvalidMmioRange);
        }
        // SAFETY: The range is checked to be inside the mapped window.
        Ok(unsafe { self.base.as_ptr().add(offset) })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriverVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

pub trait Driver {
    fn name(&self) -> &'static str;
    fn version(&self) -> DriverVersion;
    fn supports(&self, device: &PciDevice) -> bool;
    fn resources(&self, device: &PciDevice) -> Result<&'static [Resource], HalError>;
    fn initialize(&self, device: &PciDevice) -> Result<(), HalError>;
    fn shutdown(&self, device: &PciDevice) -> Result<(), HalError>;
}

/// # Safety
/// Implementors must perform port accesses only according to the active architecture contract.
pub unsafe trait PortIo {
    /// # Safety
    /// The caller must own or otherwise be authorized to access `port`.
    unsafe fn read_u8(&mut self, port: u16) -> u8;
    /// # Safety
    /// The caller must own or otherwise be authorized to access `port`.
    unsafe fn write_u8(&mut self, port: u16, value: u8);
    /// # Safety
    /// The caller must own or otherwise be authorized to access `port`.
    unsafe fn read_u32(&mut self, port: u16) -> u32;
    /// # Safety
    /// The caller must own or otherwise be authorized to access `port`.
    unsafe fn write_u32(&mut self, port: u16, value: u32);
}

pub struct ResourceManager<const LIMIT: usize> {
    resources: [Option<Resource>; LIMIT],
    count: usize,
}

impl<const LIMIT: usize> ResourceManager<LIMIT> {
    pub const fn new() -> Self {
        Self {
            resources: [None; LIMIT],
            count: 0,
        }
    }

    pub fn reserve(&mut self, resource: Resource) -> Result<(), HalError> {
        if self.resources[..self.count]
            .iter()
            .flatten()
            .any(|existing| {
                existing.kind == resource.kind
                    && existing.start < resource.end_exclusive()
                    && resource.start < existing.end_exclusive()
            })
        {
            return Err(HalError::ResourceConflict);
        }
        if self.count == LIMIT {
            return Err(HalError::ResourceTableFull);
        }
        self.resources[self.count] = Some(resource);
        self.count += 1;
        Ok(())
    }

    pub fn release(&mut self, resource: Resource) -> Result<(), HalError> {
        let Some(index) = self.resources[..self.count]
            .iter()
            .position(|entry| *entry == Some(resource))
        else {
            return Err(HalError::ResourceNotReserved);
        };
        for move_index in index..self.count - 1 {
            self.resources[move_index] = self.resources[move_index + 1];
        }
        self.count -= 1;
        self.resources[self.count] = None;
        Ok(())
    }
}

impl<const LIMIT: usize> Default for ResourceManager<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct Binding {
    driver: &'static dyn Driver,
    address: PciAddress,
    device: PciDevice,
    resources: &'static [Resource],
}

pub struct DriverFramework<
    const DRIVER_LIMIT: usize,
    const DEVICE_LIMIT: usize,
    const RESOURCE_LIMIT: usize = 64,
> {
    drivers: [Option<&'static dyn Driver>; DRIVER_LIMIT],
    driver_count: usize,
    bindings: [Option<Binding>; DEVICE_LIMIT],
    binding_count: usize,
    resources: ResourceManager<RESOURCE_LIMIT>,
}

impl<const DRIVER_LIMIT: usize, const DEVICE_LIMIT: usize, const RESOURCE_LIMIT: usize>
    DriverFramework<DRIVER_LIMIT, DEVICE_LIMIT, RESOURCE_LIMIT>
{
    pub const fn new() -> Self {
        Self {
            drivers: [None; DRIVER_LIMIT],
            driver_count: 0,
            bindings: [None; DEVICE_LIMIT],
            binding_count: 0,
            resources: ResourceManager::new(),
        }
    }

    pub fn register(&mut self, driver: &'static dyn Driver) -> Result<(), HalError> {
        if self.drivers[..self.driver_count]
            .iter()
            .flatten()
            .any(|registered| registered.name() == driver.name())
        {
            return Err(HalError::DuplicateDriver);
        }
        if self.driver_count == DRIVER_LIMIT {
            return Err(HalError::DriverRegistryFull);
        }
        self.drivers[self.driver_count] = Some(driver);
        self.driver_count += 1;
        Ok(())
    }

    pub fn bind(&mut self, device: PciDevice) -> Result<Option<&'static str>, HalError> {
        if self.bindings[..self.binding_count]
            .iter()
            .flatten()
            .any(|binding| binding.address == device.address)
        {
            return Err(HalError::DeviceAlreadyBound);
        }
        if self.binding_count == DEVICE_LIMIT {
            return Err(HalError::DriverRegistryFull);
        }
        let Some(driver) = self.drivers[..self.driver_count]
            .iter()
            .flatten()
            .find(|driver| driver.supports(&device))
            .copied()
        else {
            return Ok(None);
        };
        let required = driver.resources(&device)?;
        let mut reserved_count = 0;
        for resource in required {
            if let Err(error) = self.resources.reserve(*resource) {
                for reserved in &required[..reserved_count] {
                    self.resources.release(*reserved)?;
                }
                return Err(error);
            }
            reserved_count += 1;
        }
        if let Err(error) = driver.initialize(&device) {
            for resource in required {
                self.resources.release(*resource)?;
            }
            return Err(error);
        }
        self.bindings[self.binding_count] = Some(Binding {
            driver,
            address: device.address,
            device,
            resources: required,
        });
        self.binding_count += 1;
        Ok(Some(driver.name()))
    }

    pub fn shutdown(&mut self, address: PciAddress) -> Result<(), HalError> {
        let Some(index) = self.bindings[..self.binding_count]
            .iter()
            .position(|binding| binding.is_some_and(|binding| binding.address == address))
        else {
            return Err(HalError::DeviceNotBound);
        };
        let binding = self.bindings[index].ok_or(HalError::DeviceNotBound)?;
        binding.driver.shutdown(&binding.device)?;
        for resource in binding.resources {
            self.resources.release(*resource)?;
        }
        for move_index in index..self.binding_count - 1 {
            self.bindings[move_index] = self.bindings[move_index + 1];
        }
        self.binding_count -= 1;
        self.bindings[self.binding_count] = None;
        Ok(())
    }
}

impl<const DRIVER_LIMIT: usize, const DEVICE_LIMIT: usize, const RESOURCE_LIMIT: usize> Default
    for DriverFramework<DRIVER_LIMIT, DEVICE_LIMIT, RESOURCE_LIMIT>
{
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDriver;

    static TEST_RESOURCE: Resource = Resource {
        kind: ResourceKind::Mmio,
        start: 0x4000,
        length: 0x1000,
    };
    static TEST_RESOURCES: [Resource; 1] = [TEST_RESOURCE];

    impl Driver for TestDriver {
        fn name(&self) -> &'static str {
            "test"
        }
        fn version(&self) -> DriverVersion {
            DriverVersion {
                major: 1,
                minor: 0,
                patch: 0,
            }
        }
        fn supports(&self, device: &PciDevice) -> bool {
            device.vendor_id == 0x1234
        }
        fn resources(&self, _device: &PciDevice) -> Result<&'static [Resource], HalError> {
            Ok(&TEST_RESOURCES)
        }
        fn initialize(&self, _device: &PciDevice) -> Result<(), HalError> {
            Ok(())
        }
        fn shutdown(&self, _device: &PciDevice) -> Result<(), HalError> {
            Ok(())
        }
    }

    static TEST_DRIVER: TestDriver = TestDriver;

    fn device() -> PciDevice {
        PciDevice {
            address: PciAddress {
                segment: 0,
                bus: 0,
                device: 1,
                function: 0,
            },
            vendor_id: 0x1234,
            device_id: 0x5678,
            class_code: 3,
            subclass: 0,
            programming_interface: 0,
            revision: 1,
            header_type: 0,
        }
    }

    #[test]
    fn driver_registry_binds_and_shuts_down_supported_device() {
        let mut framework = DriverFramework::<2, 2>::new();
        framework.register(&TEST_DRIVER).unwrap();
        assert_eq!(framework.bind(device()), Ok(Some("test")));
        assert_eq!(framework.bind(device()), Err(HalError::DeviceAlreadyBound));
        assert_eq!(framework.shutdown(device().address), Ok(()));
        assert_eq!(
            framework.shutdown(device().address),
            Err(HalError::DeviceNotBound)
        );
    }

    #[test]
    fn driver_binding_reserves_resources_and_releases_them_on_shutdown() {
        let mut framework = DriverFramework::<2, 2>::new();
        framework.register(&TEST_DRIVER).unwrap();
        assert_eq!(framework.bind(device()), Ok(Some("test")));

        let mut second_device = device();
        second_device.address.device = 2;
        assert_eq!(
            framework.bind(second_device),
            Err(HalError::ResourceConflict)
        );
        assert_eq!(framework.shutdown(device().address), Ok(()));
        assert_eq!(framework.resources.reserve(TEST_RESOURCE), Ok(()));
    }

    #[test]
    fn mmio_window_enforces_alignment_and_bounds() {
        #[repr(align(4))]
        struct Registers([u8; 8]);

        let mut registers = Registers([0; 8]);
        // SAFETY: The aligned test buffer is exclusively owned and large enough for two u32s.
        let mut window =
            unsafe { MmioWindow::from_mapped(registers.0.as_mut_ptr(), registers.0.len()) }
                .unwrap();
        window.write_u32(4, 0x1234_5678).unwrap();
        assert_eq!(window.read_u32(4), Ok(0x1234_5678));
        assert_eq!(window.read_u32(2), Err(HalError::UnalignedMmioAccess));
        assert_eq!(window.read_u32(8), Err(HalError::InvalidMmioRange));
        // SAFETY: The buffer is still live; this intentionally verifies that unaligned MMIO
        // windows are rejected before any typed access is possible.
        assert_eq!(
            unsafe { MmioWindow::from_mapped(registers.0.as_mut_ptr().add(1), 4) }.err(),
            Some(HalError::InvalidMmioRange)
        );
    }

    #[test]
    fn resource_manager_detects_overlapping_ranges() {
        let mut resources = ResourceManager::<2>::new();
        let first = Resource::new(ResourceKind::Mmio, 0x1000, 0x1000).unwrap();
        let overlap = Resource::new(ResourceKind::Mmio, 0x1800, 0x1000).unwrap();
        let separate_port = Resource::new(ResourceKind::IoPort, 0x1000, 0x10).unwrap();
        resources.reserve(first).unwrap();
        assert_eq!(resources.reserve(overlap), Err(HalError::ResourceConflict));
        resources.reserve(separate_port).unwrap();
        assert_eq!(resources.release(first), Ok(()));
    }
}
