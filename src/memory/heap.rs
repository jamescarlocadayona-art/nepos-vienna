use core::{
    alloc::{GlobalAlloc, Layout},
    ptr::null_mut,
    sync::atomic::{AtomicBool, Ordering},
};

const HEAP_SIZE: usize = 1024 * 1024;
const ALIGN: usize = 16;
const MAGIC: u64 = 0x4e45_504f_5348_4541;

#[repr(align(4096))]
struct Heap([u8; HEAP_SIZE]);

static mut HEAP: Heap = Heap([0; HEAP_SIZE]);
static LOCKED: AtomicBool = AtomicBool::new(false);
static mut INITIALIZED: bool = false;
static mut FREE_HEAD: *mut Block = null_mut();

#[repr(C)]
struct Block {
    magic: u64,
    size: usize,
    payload_offset: usize,
    free: bool,
    next: *mut Block,
}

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

pub fn init() {
    let _guard = LockGuard::acquire();
    // SAFETY: Called once during single-core initialization; HEAP is static and aligned.
    unsafe {
        let base = core::ptr::addr_of_mut!(HEAP.0).cast::<u8>();
        core::ptr::write(
            base.cast::<Block>(),
            Block {
                magic: MAGIC,
                size: HEAP_SIZE - aligned_header_size(),
                payload_offset: 0,
                free: true,
                next: null_mut(),
            },
        );
        FREE_HEAD = base.cast();
        INITIALIZED = true;
    }
}

pub fn kmalloc(size: usize, alignment: usize) -> *mut u8 {
    if size == 0 || alignment == 0 || !alignment.is_power_of_two() {
        return null_mut();
    }
    let _guard = LockGuard::acquire();
    // SAFETY: The lock serializes heap metadata; bounds are checked before splitting.
    unsafe {
        if !INITIALIZED {
            return null_mut();
        }
        let mut current = FREE_HEAD;
        while !current.is_null() {
            let block = &mut *current;
            if block.magic != MAGIC {
                return null_mut();
            }
            if block.free {
                let payload = (current as usize)
                    .checked_add(aligned_header_size())
                    .and_then(|value| align_up(value, alignment));
                if let Some(payload) = payload {
                    if let Some(offset) = payload.checked_sub(current as usize) {
                        if let Some(used) = offset
                            .checked_sub(aligned_header_size())
                            .and_then(|value| value.checked_add(size))
                            .and_then(|value| align_up(value, ALIGN))
                        {
                            if used <= block.size {
                                split_block(current, used);
                                (*current).payload_offset = offset;
                                (*current).free = false;
                                return payload as *mut u8;
                            }
                        }
                    }
                }
            }
            current = block.next;
        }
    }
    null_mut()
}

pub unsafe fn kfree(pointer: *mut u8) -> Result<(), &'static str> {
    if pointer.is_null() {
        return Ok(());
    }
    let _guard = LockGuard::acquire();
    // SAFETY: The heap range is checked before walking its internally maintained block list.
    unsafe {
        let base = core::ptr::addr_of_mut!(HEAP.0) as usize;
        let end = base + HEAP_SIZE;
        let address = pointer as usize;
        if address < base + aligned_header_size() || address >= end {
            return Err("pointer is outside the kernel heap");
        }
        if !INITIALIZED {
            return Err("kernel heap is not initialized");
        }
        let mut current = FREE_HEAD;
        while !current.is_null() {
            if (*current).magic != MAGIC {
                return Err("heap metadata is corrupt");
            }
            let expected = (current as usize)
                .checked_add((*current).payload_offset)
                .ok_or("heap metadata is corrupt")?;
            if expected == address {
                if (*current).free {
                    return Err("heap block was already freed");
                }
                (*current).free = true;
                coalesce();
                return Ok(());
            }
            current = (*current).next;
        }
        Err("pointer is not an allocation returned by kmalloc")
    }
}

unsafe fn split_block(block: *mut Block, used: usize) {
    // SAFETY: The caller checked `used <= block.size` and the residual space before splitting.
    unsafe {
        let header = aligned_header_size();
        let current = &mut *block;
        if current.size >= used.saturating_add(header).saturating_add(ALIGN) {
            let next = block.cast::<u8>().add(header + used).cast::<Block>();
            core::ptr::write(
                next,
                Block {
                    magic: MAGIC,
                    size: current.size - used - header,
                    payload_offset: 0,
                    free: true,
                    next: current.next,
                },
            );
            current.size = used;
            current.next = next;
        }
    }
}

unsafe fn coalesce() {
    // SAFETY: Caller holds the heap lock; all list nodes originate within the heap.
    unsafe {
        let mut current = FREE_HEAD;
        while !current.is_null() {
            let next = (*current).next;
            if !next.is_null()
                && (*current).free
                && (*next).free
                && (current as usize) + aligned_header_size() + (*current).size == next as usize
            {
                (*current).size += aligned_header_size() + (*next).size;
                (*current).next = (*next).next;
            } else {
                current = next;
            }
        }
    }
}

const fn aligned_header_size() -> usize {
    (core::mem::size_of::<Block>() + ALIGN - 1) & !(ALIGN - 1)
}

fn align_up(value: usize, alignment: usize) -> Option<usize> {
    value
        .checked_add(alignment - 1)
        .map(|aligned| aligned & !(alignment - 1))
}

pub struct KernelAllocator;

// SAFETY: Allocations are serialized by the heap lock, and deallocations validate heap ownership.
unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        kmalloc(layout.size(), layout.align())
    }

    unsafe fn dealloc(&self, pointer: *mut u8, _layout: Layout) {
        // A failed deallocation is a contract violation; panic routes to the kernel panic handler.
        // SAFETY: GlobalAlloc requires callers to pass a pointer returned by this allocator.
        if unsafe { kfree(pointer) }.is_err() {
            panic!("invalid global heap deallocation");
        }
    }
}

#[cfg(target_os = "none")]
#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocator_checks_requests_alignment_independence_and_reuse() {
        init();
        assert!(kmalloc(0, 8).is_null());
        assert!(kmalloc(8, 3).is_null());
        let first = kmalloc(1, 16);
        let second = kmalloc(511, 64);
        let third = kmalloc(4097, 4096);
        assert!(!first.is_null());
        assert!(!second.is_null());
        assert!(!third.is_null());
        assert_eq!((first as usize) % 16, 0);
        assert_eq!((second as usize) % 64, 0);
        assert_eq!((third as usize) % 4096, 0);
        assert_ne!(first, second);
        assert_ne!(second, third);
        assert_eq!(unsafe { kfree(second) }, Ok(()));
        assert_eq!(unsafe { kfree(first) }, Ok(()));
        assert_eq!(unsafe { kfree(third) }, Ok(()));
        assert_eq!(unsafe { kfree(first) }, Err("heap block was already freed"));
        let reused = kmalloc(HEAP_SIZE - 256, 16);
        assert!(!reused.is_null());
        assert_eq!(unsafe { kfree(reused) }, Ok(()));
        assert!(kmalloc(HEAP_SIZE * 2, 8).is_null());
        assert_eq!(unsafe { kfree(null_mut()) }, Ok(()));
        let allocation = kmalloc(32, 16);
        assert_eq!(
            unsafe { kfree(allocation.wrapping_add(1)) },
            Err("pointer is not an allocation returned by kmalloc")
        );
    }
}
