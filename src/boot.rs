use limine::{
    memory_map::EntryType,
    paging::Mode,
    request::{
        FramebufferRequest, HhdmRequest, MemoryMapRequest, PagingModeRequest, RequestsEndMarker,
        RequestsStartMarker, RsdpRequest, StackSizeRequest,
    },
    response::{FramebufferResponse, HhdmResponse, MemoryMapResponse, RsdpResponse},
    BaseRevision,
};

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
    Ok(BootInfo {
        memory_map,
        hhdm,
        rsdp: RSDP_REQUEST.get_response(),
        framebuffer: FRAMEBUFFER_REQUEST.get_response(),
    })
}
