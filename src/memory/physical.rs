use core::sync::atomic::{AtomicBool, Ordering};
use limine::{memory_map::EntryType, response::MemoryMapResponse};

const PAGE_SIZE: u64 = 4096;
const MAX_REGIONS: usize = 256;
const MAX_FREE_REGIONS: usize = 512;

#[derive(Clone, Copy)]
struct Region {
    start: u64,
    end: u64,
}

const EMPTY_REGION: Region = Region { start: 0, end: 0 };

static LOCKED: AtomicBool = AtomicBool::new(false);
static mut REGIONS: [Region; MAX_REGIONS] = [EMPTY_REGION; MAX_REGIONS];
static mut REGION_COUNT: usize = 0;
static mut FREE_REGIONS: [Region; MAX_FREE_REGIONS] = [EMPTY_REGION; MAX_FREE_REGIONS];
static mut FREE_REGION_COUNT: usize = 0;

struct LockGuard;

impl LockGuard {
    fn acquire() -> Self {
        while LOCKED
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        Self
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        LOCKED.store(false, Ordering::Release);
    }
}

pub fn init(response: &MemoryMapResponse) -> Result<usize, &'static str> {
    let _guard = LockGuard::acquire();
    let mut total = 0usize;
    // SAFETY: The allocator is initialized once before interrupts or other cores are enabled.
    unsafe {
        let regions = core::ptr::addr_of_mut!(REGIONS);
        let count = core::ptr::addr_of_mut!(REGION_COUNT);
        let free_regions = core::ptr::addr_of_mut!(FREE_REGIONS);
        let free_count = core::ptr::addr_of_mut!(FREE_REGION_COUNT);
        *count = 0;
        *free_count = 0;
        for entry in response.entries() {
            if entry.entry_type != EntryType::USABLE {
                continue;
            }
            if *count == MAX_REGIONS {
                return Err("memory map exceeds the physical allocator region limit");
            }
            let end = entry
                .base
                .checked_add(entry.length)
                .ok_or("memory map contains an overflowing physical range")?;
            let start = entry
                .base
                .checked_add(PAGE_SIZE - 1)
                .ok_or("memory map contains an overflowing physical range")?
                & !(PAGE_SIZE - 1);
            let end = end & !(PAGE_SIZE - 1);
            if start >= end {
                continue;
            }
            let range = Region { start, end };
            (*regions)[*count] = range;
            (*free_regions)[*free_count] = range;
            *count += 1;
            *free_count += 1;
            total = total
                .checked_add(((end - start) / PAGE_SIZE) as usize)
                .ok_or("usable physical frame count overflows usize")?;
        }
    }
    Ok(total)
}

pub fn allocate_frame() -> Option<u64> {
    let _guard = LockGuard::acquire();
    // SAFETY: Access is serialized by LOCKED; free extents were validated at initialization.
    unsafe {
        let free_regions = core::ptr::addr_of_mut!(FREE_REGIONS);
        let count = *core::ptr::addr_of!(FREE_REGION_COUNT);
        for index in 0..count {
            let region = &mut (*free_regions)[index];
            if region.start < region.end {
                let frame = region.start;
                region.start += PAGE_SIZE;
                if region.start == region.end {
                    for move_index in index..count - 1 {
                        (*free_regions)[move_index] = (*free_regions)[move_index + 1];
                    }
                    *core::ptr::addr_of_mut!(FREE_REGION_COUNT) -= 1;
                }
                return Some(frame);
            }
        }
    }
    None
}

pub fn allocate_contiguous_frames(
    frame_count: usize,
    alignment_bytes: u64,
    max_address_exclusive: u64,
) -> Option<u64> {
    if frame_count == 0 || !alignment_bytes.is_power_of_two() || max_address_exclusive == 0 {
        return None;
    }
    let alignment = alignment_bytes.max(PAGE_SIZE);
    let length = u64::try_from(frame_count).ok()?.checked_mul(PAGE_SIZE)?;
    let _guard = LockGuard::acquire();
    // SAFETY: The allocator lock serializes edits to the free-range table.
    unsafe {
        let regions = &mut *core::ptr::addr_of_mut!(FREE_REGIONS);
        let count = &mut *core::ptr::addr_of_mut!(FREE_REGION_COUNT);
        allocate_from_free_regions(regions, count, length, alignment, max_address_exclusive)
    }
}

fn allocate_from_free_regions(
    regions: &mut [Region],
    count: &mut usize,
    length: u64,
    alignment: u64,
    max_address_exclusive: u64,
) -> Option<u64> {
    if length == 0
        || !alignment.is_power_of_two()
        || alignment < PAGE_SIZE
        || max_address_exclusive == 0
    {
        return None;
    }
    for index in 0..*count {
        let region = regions[index];
        let Some(rounded_start) = region.start.checked_add(alignment - 1) else {
            continue;
        };
        let start = rounded_start & !(alignment - 1);
        let Some(end) = start.checked_add(length) else {
            continue;
        };
        if end > region.end || end > max_address_exclusive {
            continue;
        }
        let prefix = start - region.start;
        let suffix = region.end - end;
        if prefix != 0 && suffix != 0 {
            if *count == regions.len() {
                continue;
            }
            for move_index in (index + 1..=*count).rev() {
                regions[move_index] = regions[move_index - 1];
            }
            regions[index] = Region {
                start: region.start,
                end: start,
            };
            regions[index + 1] = Region {
                start: end,
                end: region.end,
            };
            *count += 1;
        } else if prefix != 0 {
            regions[index].end = start;
        } else if suffix != 0 {
            regions[index].start = end;
        } else {
            for move_index in index..*count - 1 {
                regions[move_index] = regions[move_index + 1];
            }
            *count -= 1;
        }
        return Some(start);
    }
    None
}

pub fn free_frame(frame: u64) -> Result<(), &'static str> {
    if frame % PAGE_SIZE != 0 {
        return Err("physical frame address is not page-aligned");
    }
    let _guard = LockGuard::acquire();
    // SAFETY: Access is serialized; original regions establish which frames are managed.
    unsafe {
        let regions = core::ptr::addr_of!(REGIONS);
        let region_count = *core::ptr::addr_of!(REGION_COUNT);
        let frame_end = frame
            .checked_add(PAGE_SIZE)
            .ok_or("physical frame address overflows")?;
        if !(0..region_count)
            .any(|index| frame >= (*regions)[index].start && frame_end <= (*regions)[index].end)
        {
            return Err("frame is outside usable physical memory");
        }

        let free_regions = core::ptr::addr_of_mut!(FREE_REGIONS);
        let free_count = *core::ptr::addr_of!(FREE_REGION_COUNT);
        let insertion = (0..free_count)
            .position(|index| (*free_regions)[index].start >= frame)
            .unwrap_or(free_count);
        if insertion > 0 && (*free_regions)[insertion - 1].end > frame {
            return Err("physical frame is already free");
        }
        if insertion < free_count && (*free_regions)[insertion].start < frame_end {
            return Err("physical frame is already free");
        }

        let joins_previous = insertion > 0 && (*free_regions)[insertion - 1].end == frame;
        let joins_next = insertion < free_count && (*free_regions)[insertion].start == frame_end;
        if joins_previous {
            (*free_regions)[insertion - 1].end = if joins_next {
                (*free_regions)[insertion].end
            } else {
                frame_end
            };
            if joins_next {
                for move_index in insertion..free_count - 1 {
                    (*free_regions)[move_index] = (*free_regions)[move_index + 1];
                }
                *core::ptr::addr_of_mut!(FREE_REGION_COUNT) -= 1;
            }
            return Ok(());
        }
        if joins_next {
            (*free_regions)[insertion].start = frame;
            return Ok(());
        }
        if free_count == MAX_FREE_REGIONS {
            return Err("physical free-range table is full");
        }
        for move_index in (insertion..free_count).rev() {
            (*free_regions)[move_index + 1] = (*free_regions)[move_index];
        }
        (*free_regions)[insertion] = Region {
            start: frame,
            end: frame_end,
        };
        *core::ptr::addr_of_mut!(FREE_REGION_COUNT) += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocates_aligned_contiguous_ranges_and_splits_free_regions() {
        let mut regions = [EMPTY_REGION; 4];
        regions[0] = Region {
            start: 0x1000,
            end: 0x9000,
        };
        let mut count = 1;
        assert_eq!(
            allocate_from_free_regions(&mut regions, &mut count, 0x2000, 0x4000, 0x9000),
            Some(0x4000)
        );
        assert_eq!(count, 2);
        assert_eq!(regions[0].start, 0x1000);
        assert_eq!(regions[0].end, 0x4000);
        assert_eq!(regions[1].start, 0x6000);
        assert_eq!(regions[1].end, 0x9000);
    }

    #[test]
    fn contiguous_allocator_rejects_bad_alignment_and_address_limits() {
        let mut regions = [EMPTY_REGION; 2];
        regions[0] = Region {
            start: 0x1000,
            end: 0x9000,
        };
        let mut count = 1;
        assert_eq!(
            allocate_from_free_regions(&mut regions, &mut count, 0x2000, 0x3000, 0x9000),
            None
        );
        assert_eq!(
            allocate_from_free_regions(&mut regions, &mut count, 0x2000, 0x4000, 0x5000),
            None
        );
        assert_eq!(count, 1);
    }
}
