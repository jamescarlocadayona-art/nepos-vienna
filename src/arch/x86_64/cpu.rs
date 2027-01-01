#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuVendor {
    Intel,
    Amd,
    Other([u8; 12]),
}

impl CpuVendor {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Intel => "GenuineIntel",
            Self::Amd => "AuthenticAMD",
            Self::Other(bytes) => core::str::from_utf8(bytes).unwrap_or("Unknown vendor"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CpuFeatures {
    pub apic: bool,
    pub msr: bool,
    pub sse2: bool,
    pub x2apic: bool,
    pub nx: bool,
    pub long_mode: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CpuInfo {
    pub vendor: CpuVendor,
    pub max_basic_leaf: u32,
    pub family: u16,
    pub model: u8,
    pub stepping: u8,
    pub logical_processors: u16,
    pub physical_cores: Option<u8>,
    pub brand: Option<[u8; 48]>,
    pub features: CpuFeatures,
}

impl CpuInfo {
    pub fn brand_name(&self) -> Option<&str> {
        let brand = self.brand.as_ref()?;
        core::str::from_utf8(brand)
            .ok()
            .map(|value| value.trim_matches(|character| character == ' ' || character == '\0'))
            .filter(|value| !value.is_empty())
    }
}

pub fn init() -> CpuInfo {
    let base = core::arch::x86_64::__cpuid(0);
    let mut vendor = [0; 12];
    vendor[0..4].copy_from_slice(&base.ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&base.edx.to_le_bytes());
    vendor[8..12].copy_from_slice(&base.ecx.to_le_bytes());
    let vendor = match &vendor {
        b"GenuineIntel" => CpuVendor::Intel,
        b"AuthenticAMD" => CpuVendor::Amd,
        other => CpuVendor::Other(*other),
    };

    let leaf1 = (base.eax >= 1).then(|| core::arch::x86_64::__cpuid(1));
    let signature = leaf1.map_or(0, |leaf| leaf.eax);
    let (family, model, stepping) = nepos_kernel::cpu::decode_signature(signature);

    let extended_max = core::arch::x86_64::__cpuid(0x8000_0000).eax;
    let extended_features =
        (extended_max >= 0x8000_0001).then(|| core::arch::x86_64::__cpuid(0x8000_0001));
    let nx = extended_features.is_some_and(|leaf| leaf.edx & (1 << 20) != 0);
    let long_mode = extended_features.is_some_and(|leaf| leaf.edx & (1 << 29) != 0);

    let topology = if base.eax >= 0x1f {
        Some(core::arch::x86_64::__cpuid_count(0x1f, 0))
    } else if base.eax >= 0x0b {
        Some(core::arch::x86_64::__cpuid_count(0x0b, 0))
    } else {
        None
    };
    let logical_processors = topology
        .map(|leaf| (leaf.ebx & 0xffff) as u16)
        .filter(|count| *count != 0)
        .or_else(|| {
            leaf1
                .map(|leaf| ((leaf.ebx >> 16) & 0xff) as u16)
                .filter(|count| *count != 0)
        })
        .unwrap_or(1);
    let physical_cores = (base.eax >= 4)
        .then(|| core::arch::x86_64::__cpuid_count(4, 0))
        .and_then(|leaf| {
            if leaf.eax & 0x1f == 0 {
                None
            } else {
                Some((((leaf.eax >> 26) & 0x3f) + 1) as u8)
            }
        });

    let features = CpuFeatures {
        apic: leaf1.is_some_and(|leaf| leaf.edx & (1 << 9) != 0),
        msr: leaf1.is_some_and(|leaf| leaf.edx & (1 << 5) != 0),
        sse2: leaf1.is_some_and(|leaf| leaf.edx & (1 << 26) != 0),
        x2apic: leaf1.is_some_and(|leaf| leaf.ecx & (1 << 21) != 0),
        nx,
        long_mode,
    };

    let brand = if extended_max >= 0x8000_0004 {
        let mut bytes = [0; 48];
        for index in 0..3 {
            let leaf = core::arch::x86_64::__cpuid(0x8000_0002 + index);
            let words = [leaf.eax, leaf.ebx, leaf.ecx, leaf.edx];
            for (word_index, word) in words.iter().enumerate() {
                let offset = index as usize * 16 + word_index * 4;
                bytes[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
            }
        }
        Some(bytes)
    } else {
        None
    };

    if nx {
        const EFER: u32 = 0xc000_0080;
        const EFER_NXE: u64 = 1 << 11;
        // SAFETY: NX was reported by CPUID and kernel code runs at ring 0.
        unsafe {
            let current = read_msr(EFER);
            write_msr(EFER, current | EFER_NXE);
        }
    }
    super::paging::set_nx_enabled(nx);

    CpuInfo {
        vendor,
        max_basic_leaf: base.eax,
        family,
        model,
        stepping,
        logical_processors,
        physical_cores,
        brand,
        features,
    }
}

unsafe fn read_msr(msr: u32) -> u64 {
    let low: u32;
    let high: u32;
    // SAFETY: The caller guarantees this MSR is implemented and accessible at ring 0.
    unsafe {
        core::arch::asm!(
            "rdmsr",
            in("ecx") msr,
            out("eax") low,
            out("edx") high,
            options(nomem, nostack)
        )
    };
    ((high as u64) << 32) | low as u64
}

unsafe fn write_msr(msr: u32, value: u64) {
    // SAFETY: The caller guarantees this MSR is implemented and accessible at ring 0.
    unsafe {
        core::arch::asm!(
            "wrmsr",
            in("ecx") msr,
            in("eax") value as u32,
            in("edx") (value >> 32) as u32,
            options(nomem, nostack)
        )
    };
}
