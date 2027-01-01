use core::{
    ptr::NonNull,
    sync::atomic::{fence, Ordering},
};

use crate::{arch::x86_64::paging, memory::physical};

const PAGE_SIZE: usize = 4096;
const MAX_PHYSICAL_ADDRESS_EXCLUSIVE: u64 = 1 << 52;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaError {
    InvalidLength,
    InvalidAlignment,
    AddressLimit,
    OutOfFrames,
    InvalidMapping,
}

pub struct DmaBuffer {
    physical_address: u64,
    virtual_address: NonNull<u8>,
    length: usize,
    allocated_length: usize,
}

impl DmaBuffer {
    pub fn allocate(
        length: usize,
        alignment: usize,
        max_address_exclusive: u64,
    ) -> Result<Self, DmaError> {
        if length == 0 {
            return Err(DmaError::InvalidLength);
        }
        if alignment == 0 || !alignment.is_power_of_two() {
            return Err(DmaError::InvalidAlignment);
        }
        let alignment = alignment.max(PAGE_SIZE);
        let allocated_length = length
            .checked_add(PAGE_SIZE - 1)
            .map(|rounded| rounded & !(PAGE_SIZE - 1))
            .ok_or(DmaError::InvalidLength)?;
        let frame_count = allocated_length / PAGE_SIZE;
        let address_limit = max_address_exclusive.min(MAX_PHYSICAL_ADDRESS_EXCLUSIVE);
        let physical_address =
            physical::allocate_contiguous_frames(frame_count, alignment as u64, address_limit)
                .ok_or(DmaError::OutOfFrames)?;
        let physical_end = physical_address
            .checked_add(allocated_length as u64)
            .ok_or(DmaError::AddressLimit)?;
        if physical_end > address_limit {
            return Err(DmaError::AddressLimit);
        }
        let virtual_address = paging::hhdm_address(physical_address, allocated_length)
            .map_err(|_| DmaError::InvalidMapping)?;
        let pointer = NonNull::new(virtual_address as *mut u8).ok_or(DmaError::InvalidMapping)?;
        // SAFETY: The physical allocator reserved this entire page-aligned range from usable
        // memory, and Limine's HHDM maps usable physical memory. The range is zeroed before DMA
        // ownership is handed to a device.
        unsafe { core::ptr::write_bytes(pointer.as_ptr(), 0, allocated_length) };
        Ok(Self {
            physical_address,
            virtual_address: pointer,
            length,
            allocated_length,
        })
    }

    pub const fn physical_address(&self) -> u64 {
        self.physical_address
    }

    pub const fn len(&self) -> usize {
        self.length
    }

    pub const fn allocated_len(&self) -> usize {
        self.allocated_length
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.virtual_address.as_ptr()
    }

    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.virtual_address.as_ptr()
    }

    pub fn sync_for_device(&self) {
        fence(Ordering::Release);
    }

    pub fn sync_for_cpu(&self) {
        fence(Ordering::Acquire);
    }
}
