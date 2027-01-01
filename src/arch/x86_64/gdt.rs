use core::arch::asm;

#[repr(C, packed)]
struct DescriptorTablePointer {
    limit: u16,
    base: u64,
}

static mut GDT: [u64; 3] = [0, 0x00af_9a00_0000_ffff, 0x00af_9200_0000_ffff];

pub fn init() {
    let pointer = DescriptorTablePointer {
        limit: (core::mem::size_of::<[u64; 3]>() - 1) as u16,
        base: core::ptr::addr_of!(GDT) as u64,
    };
    // SAFETY: GDT is static, correctly sized, and contains ring-0 64-bit code/data descriptors.
    unsafe {
        asm!(
            "lgdt [{ptr}]",
            "push 0x08",
            "lea rax, [rip + 2f]",
            "push rax",
            "retfq",
            "2:",
            "mov ax, 0x10",
            "mov ds, ax",
            "mov es, ax",
            "mov ss, ax",
            ptr = in(reg) &pointer,
            out("rax") _,
        );
    }
}
