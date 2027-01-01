use limine::{
    memory_map::EntryType,
    paging::Mode,
    request::{
        FramebufferRequest, HhdmRequest, MemoryMapRequest, ModuleRequest, PagingModeRequest,
        RequestsEndMarker, RequestsStartMarker, RsdpRequest, StackSizeRequest,
    },
    response::{FramebufferResponse, HhdmResponse, MemoryMapResponse, RsdpResponse},
    BaseRevision,
};

use nepos_kernel::initramfs::{BootEnvironment, Initramfs, MAX_ARCHIVE_BYTES};

const INITRAMFS_MODULE_PATH: &[u8] = b"/boot/nepos-initramfs.cpio";

#[used]
#[link_section = ".limine_requests_start"]
static REQUESTS_START: RequestsStartMarker = RequestsStartMarker::new();

#[used]
#[link_section = ".limine_requests"]
static BASE_REVISION: BaseRevision = BaseRevision::new();

#[used]
#[link_section = ".limine_requests"]
static MEMORY_MAP_REQUEST: MemoryMapRequest = MemoryMapRequest::new();

#[used]
#[link_section = ".limine_requests"]
static HHDM_REQUEST: HhdmRequest = HhdmRequest::new();

#[used]
#[link_section = ".limine_requests"]
static RSDP_REQUEST: RsdpRequest = RsdpRequest::new();

#[used]
#[link_section = ".limine_requests"]
static FRAMEBUFFER_REQUEST: FramebufferRequest = FramebufferRequest::new();

#[used]
#[link_section = ".limine_requests"]
static MODULE_REQUEST: ModuleRequest = ModuleRequest::new();

#[used]
#[link_section = ".limine_requests"]
static PAGING_MODE_REQUEST: PagingModeRequest =
    PagingModeRequest::new().with_mode(Mode::FOUR_LEVEL);

#[used]
#[link_section = ".limine_requests"]
static STACK_SIZE_REQUEST: StackSizeRequest = StackSizeRequest::new().with_size(0x100000);

#[used]
#[link_section = ".limine_requests_end"]
static REQUESTS_END: RequestsEndMarker = RequestsEndMarker::new();

pub struct BootInfo<'a> {
    pub memory_map: &'a MemoryMapResponse,
    pub hhdm: &'a HhdmResponse,
    pub rsdp: Option<&'a RsdpResponse>,
    pub framebuffer: Option<&'a FramebufferResponse>,
    pub initramfs: Initramfs<'a>,
    pub environment: BootEnvironment,
}

pub fn get() -> Result<BootInfo<'static>, &'static str> {
    if !BASE_REVISION.is_valid() || !BASE_REVISION.is_supported() {
        return Err("Limine base revision is unsupported");
    }
    let memory_map = MEMORY_MAP_REQUEST
        .get_response()
        .ok_or("Limine did not return a memory map")?;
    let hhdm = HHDM_REQUEST
        .get_response()
        .ok_or("Limine did not return an HHDM")?;
    let paging_mode = PAGING_MODE_REQUEST
        .get_response()
        .ok_or("Limine did not confirm the requested paging mode")?;
    if paging_mode.mode() != Mode::FOUR_LEVEL {
        return Err("Limine enabled an unsupported paging mode");
    }
    if !memory_map
        .entries()
        .iter()
        .any(|entry| entry.entry_type == EntryType::USABLE && entry.length >= 4096)
    {
        return Err("Limine memory map has no usable physical memory");
    }
    let modules = MODULE_REQUEST
        .get_response()
        .ok_or("Limine did not return boot modules")?;
    let loaded_modules = modules.modules();
    crate::kprintln!("Limine returned {} module(s)", loaded_modules.len());
    for (index, loaded_module) in loaded_modules.iter().enumerate() {
        crate::kprintln!(
            "Limine module {}: {:?}, {} bytes",
            index,
            loaded_module.path().to_bytes(),
            loaded_module.size()
        );
    }
    let mut matching_modules = modules
        .modules()
        .iter()
        .filter(|module| module.path().to_bytes() == INITRAMFS_MODULE_PATH);
    let module = matching_modules
        .next()
        .copied()
        .ok_or("Limine did not load the NepOS initramfs module")?;
    if matching_modules.next().is_some() {
        return Err("Limine loaded duplicate NepOS initramfs modules");
    }
    let archive_bytes = module_bytes(module, hhdm.offset() as u64, memory_map)?;
    let initramfs = Initramfs::open(archive_bytes).map_err(|error| {
        crate::kprintln!("initramfs: archive validation failed: {:?}", error);
        "NepOS initramfs archive is malformed"
    })?;
    let environment = initramfs.boot_environment().map_err(|error| {
        crate::kprintln!("initramfs: boot configuration is invalid: {:?}", error);
        "NepOS initramfs boot configuration is invalid"
    })?;
    Ok(BootInfo {
        memory_map,
        hhdm,
        rsdp: RSDP_REQUEST.get_response(),
        framebuffer: FRAMEBUFFER_REQUEST.get_response(),
        initramfs,
        environment,
    })
}

fn module_bytes<'a>(
    module: &'a limine::file::File,
    hhdm_offset: u64,
    memory_map: &MemoryMapResponse,
) -> Result<&'a [u8], &'static str> {
    let size = usize::try_from(module.size()).map_err(|_| "initramfs size is not addressable")?;
    if size == 0 || size > MAX_ARCHIVE_BYTES {
        return Err("initramfs size is outside supported bounds");
    }
    let address = module.addr() as u64;
    let (physical, virtual_address) = if let Some(physical) = address.checked_sub(hhdm_offset) {
        if module_region_contains(memory_map, physical, size as u64) {
            (physical, address)
        } else if module_region_contains(memory_map, address, size as u64) {
            let virtual_address = hhdm_offset
                .checked_add(address)
                .ok_or("initramfs HHDM address overflowed")?;
            (address, virtual_address)
        } else {
            return Err("initramfs address is outside reserved module memory");
        }
    } else if module_region_contains(memory_map, address, size as u64) {
        let virtual_address = hhdm_offset
            .checked_add(address)
            .ok_or("initramfs HHDM address overflowed")?;
        (address, virtual_address)
    } else {
        return Err("initramfs address is outside reserved module memory");
    };
    let end = physical
        .checked_add(size as u64)
        .ok_or("initramfs physical range overflowed")?;
    if !is_canonical(virtual_address)
        || !is_canonical(
            virtual_address
                .checked_add(size as u64 - 1)
                .ok_or("initramfs virtual range overflowed")?,
        )
        || end <= physical
    {
        return Err("initramfs memory range is invalid");
    }

    // The full physical range is reserved for executable/module data, and the selected pointer is
    // either Limine's mapped file address or its HHDM mapping of that validated range.
    let bytes = unsafe { core::slice::from_raw_parts(virtual_address as *const u8, size) };
    Ok(bytes)
}

fn module_region_contains(memory_map: &MemoryMapResponse, address: u64, size: u64) -> bool {
    let Some(end) = address.checked_add(size) else {
        return false;
    };
    memory_map.entries().iter().any(|entry| {
        if entry.entry_type != EntryType::EXECUTABLE_AND_MODULES {
            return false;
        }
        let Some(region_end) = entry.base.checked_add(entry.length) else {
            return false;
        };
        address >= entry.base && end <= region_end
    })
}

fn is_canonical(address: u64) -> bool {
    let upper = address >> 48;
    let sign_bit = (address >> 47) & 1;
    if sign_bit == 0 {
        upper == 0
    } else {
        upper == 0xffff
    }
}
