#![cfg_attr(target_os = "none", no_std)]

pub mod memory {
    pub mod heap;
    pub mod physical;
}

pub mod acpi;
pub mod applications;
pub mod assets;
pub mod audio;
pub mod build_info;
pub mod cellular;
pub mod collection_ii;
pub mod cpu;
pub mod crash;
pub mod cursor;
pub mod desktop;
pub mod devices;
pub mod feedback;
pub mod firmware;
pub mod graphics;
pub mod hal;
pub mod hardware;
pub mod initramfs;
pub mod legal;
pub mod network;
pub mod pci;
pub mod peripherals;
pub mod security;
pub mod services;
pub mod settings;
pub mod shell;
pub mod spotlight;
pub mod storage;
pub mod usb;
