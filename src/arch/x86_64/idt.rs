use core::arch::asm;

use super::irq;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtEntry {
    offset_low: u16,
    selector: u16,
    options: u16,
    offset_mid: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtEntry {
    const MISSING: Self = Self {
        offset_low: 0,
        selector: 0,
        options: 0,
        offset_mid: 0,
        offset_high: 0,
        reserved: 0,
    };

    const fn new(handler: usize) -> Self {
        Self {
            offset_low: handler as u16,
            selector: 0x08,
            options: 0x8e00,
            offset_mid: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }
}

#[repr(C, packed)]
struct DescriptorTablePointer {
    limit: u16,
    base: u64,
}

#[repr(C)]
pub struct InterruptFrame {
    pub instruction_pointer: u64,
    pub code_segment: u64,
    pub flags: u64,
}

static mut IDT: [IdtEntry; 256] = [IdtEntry::MISSING; 256];

core::arch::global_asm!(
    ".macro EXCEPTION_NOERR vector",
    ".global exception_stub_\\vector",
    "exception_stub_\\vector:",
    "push 0",
    "push \\vector",
    "jmp interrupt_common",
    ".pushsection .rodata.exception_stub_table, \"a\", @progbits",
    ".quad exception_stub_\\vector",
    ".popsection",
    ".endm",
    ".macro EXCEPTION_ERROR vector",
    ".global exception_stub_\\vector",
    "exception_stub_\\vector:",
    "push \\vector",
    "jmp interrupt_common",
    ".pushsection .rodata.exception_stub_table, \"a\", @progbits",
    ".quad exception_stub_\\vector",
    ".popsection",
    ".endm",
    ".pushsection .rodata.exception_stub_table, \"a\", @progbits",
    ".global exception_stub_table",
    "exception_stub_table:",
    ".popsection",
    "EXCEPTION_NOERR 0",
    "EXCEPTION_NOERR 1",
    "EXCEPTION_NOERR 2",
    "EXCEPTION_NOERR 3",
    "EXCEPTION_NOERR 4",
    "EXCEPTION_NOERR 5",
    "EXCEPTION_NOERR 6",
    "EXCEPTION_NOERR 7",
    "EXCEPTION_ERROR 8",
    "EXCEPTION_NOERR 9",
    "EXCEPTION_ERROR 10",
    "EXCEPTION_ERROR 11",
    "EXCEPTION_ERROR 12",
    "EXCEPTION_ERROR 13",
    "EXCEPTION_ERROR 14",
    "EXCEPTION_NOERR 15",
    "EXCEPTION_NOERR 16",
    "EXCEPTION_ERROR 17",
    "EXCEPTION_NOERR 18",
    "EXCEPTION_NOERR 19",
    "EXCEPTION_NOERR 20",
    "EXCEPTION_ERROR 21",
    "EXCEPTION_NOERR 22",
    "EXCEPTION_NOERR 23",
    "EXCEPTION_NOERR 24",
    "EXCEPTION_NOERR 25",
    "EXCEPTION_NOERR 26",
    "EXCEPTION_NOERR 27",
    "EXCEPTION_NOERR 28",
    "EXCEPTION_ERROR 29",
    "EXCEPTION_ERROR 30",
    "EXCEPTION_NOERR 31",
    ".global interrupt_unhandled_stub",
    "interrupt_unhandled_stub:",
    "cli",
    "push 0",
    "push 255",
    "jmp interrupt_common",
    ".macro IRQ_STUB vector",
    ".global interrupt_stub_\\vector",
    "interrupt_stub_\\vector:",
    "push 0",
    "push \\vector",
    "jmp interrupt_common",
    ".endm",
    "IRQ_STUB 32",
    "IRQ_STUB 33",
    "IRQ_STUB 34",
    "IRQ_STUB 35",
    "IRQ_STUB 36",
    "IRQ_STUB 37",
    "IRQ_STUB 38",
    "IRQ_STUB 39",
    "IRQ_STUB 40",
    "IRQ_STUB 41",
    "IRQ_STUB 42",
    "IRQ_STUB 43",
    "IRQ_STUB 44",
    "IRQ_STUB 45",
    "IRQ_STUB 46",
    "IRQ_STUB 47",
    "IRQ_STUB 48",
    "interrupt_common:",
    "cld",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov rdi, [rsp + 120]",
    "mov rsi, [rsp + 128]",
    "lea rdx, [rsp + 136]",
    "mov r12, rsp",
    "and rsp, -16",
    "call interrupt_dispatch",
    "mov rsp, r12",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "add rsp, 16",
    "iretq",
);

unsafe extern "C" {
    static exception_stub_table: [usize; 32];
    fn interrupt_unhandled_stub();
    fn interrupt_stub_32();
    fn interrupt_stub_33();
    fn interrupt_stub_34();
    fn interrupt_stub_35();
    fn interrupt_stub_36();
    fn interrupt_stub_37();
    fn interrupt_stub_38();
    fn interrupt_stub_39();
    fn interrupt_stub_40();
    fn interrupt_stub_41();
    fn interrupt_stub_42();
    fn interrupt_stub_43();
    fn interrupt_stub_44();
    fn interrupt_stub_45();
    fn interrupt_stub_46();
    fn interrupt_stub_47();
    fn interrupt_stub_48();
}

pub fn init() {
    let fallback = interrupt_unhandled_stub as *const () as usize;
    let exception_stubs = core::ptr::addr_of!(exception_stub_table).cast::<usize>();
    let irq_stubs = [
        interrupt_stub_32 as *const () as usize,
        interrupt_stub_33 as *const () as usize,
        interrupt_stub_34 as *const () as usize,
        interrupt_stub_35 as *const () as usize,
        interrupt_stub_36 as *const () as usize,
        interrupt_stub_37 as *const () as usize,
        interrupt_stub_38 as *const () as usize,
        interrupt_stub_39 as *const () as usize,
        interrupt_stub_40 as *const () as usize,
        interrupt_stub_41 as *const () as usize,
        interrupt_stub_42 as *const () as usize,
        interrupt_stub_43 as *const () as usize,
        interrupt_stub_44 as *const () as usize,
        interrupt_stub_45 as *const () as usize,
        interrupt_stub_46 as *const () as usize,
        interrupt_stub_47 as *const () as usize,
    ];
    let msi_stub = interrupt_stub_48 as *const () as usize;
    // SAFETY: Boot entry disabled interrupts; all other vectors have a terminal fallback and
    // PIC vectors 32-47 have normalized stubs that return with iretq.
    unsafe {
        let idt = core::ptr::addr_of_mut!(IDT);
        for vector in 0..256 {
            (*idt)[vector] = IdtEntry::new(fallback);
        }
        for vector in 0..32 {
            (*idt)[vector] = IdtEntry::new(core::ptr::read(exception_stubs.add(vector)));
        }
        for (index, handler) in irq_stubs.iter().enumerate() {
            (*idt)[32 + index] = IdtEntry::new(*handler);
        }
        (*idt)[48] = IdtEntry::new(msi_stub);
        let pointer = DescriptorTablePointer {
            limit: (core::mem::size_of::<[IdtEntry; 256]>() - 1) as u16,
            base: idt as u64,
        };
        asm!("lidt [{0}]", in(reg) &pointer, options(readonly, nostack, preserves_flags));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn interrupt_dispatch(
    vector: u64,
    error_code: u64,
    frame: *mut InterruptFrame,
) {
    // SAFETY: The assembly IRQ stubs pass a pointer to the processor-created interrupt frame.
    let frame = unsafe { &mut *frame };
    if (32..48).contains(&vector) {
        irq::dispatch((vector - 32) as u8, frame);
        return;
    }
    if vector == 48 {
        irq::dispatch_msi(frame);
        return;
    }
    crate::kernel::fatal_exception(vector, error_code, frame.instruction_pointer);
}
