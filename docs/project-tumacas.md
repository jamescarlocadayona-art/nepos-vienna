# Project Tumacas graphics foundation

Project Tumacas currently adds PCI display-adapter identification to the existing
graphics subsystem. It recognizes PCI display-class functions (`03xx`), records
their PCI address, vendor/device IDs, and controller subclass, and identifies
common Intel, AMD, NVIDIA, and virtual-machine vendor IDs. Unknown vendors remain
visible as unknown rather than being assigned a guessed model.

The PCI class data does not provide usable VRAM capacity or display-output
information; those fields remain unknown. Identifying a vendor is not a claim
that a particular GPU model is supported. In particular, Intel Arc and specific
Radeon or GeForce models are not distinguished or supported by this catalog.

There is no NepOS hardware GPU driver loaded. Rendering continues through the
existing CPU software drawing, software compositor, and Limine framebuffer
paths. The generic HAL already provides PCI driver registration, resource
reservation, initialization, and shutdown mechanisms. The existing
`GraphicsAccelerator` display-output contract is the current 2D acceleration
extension point. A concrete driver must bind through the HAL, validate and own
its device resources, and implement real operations before advertising
acceleration. A shared contiguous DMA buffer primitive is available for future
device drivers, but it does not yet provide BAR mapping, IOMMU isolation,
device-specific DMA ownership, or a GPU resource manager. Tumacas must reuse
the shared PCI and memory interfaces rather than add a competing DMA allocator.
No hardware implementation of that contract exists yet. No
2D/3D hardware acceleration, GPU memory management, interrupt handling, mode
switching, VSync, Vulkan, OpenGL, or DirectX support is implemented by this
foundation.

The inventory is fixed-capacity and allocation-free for kernel use. PCI
enumeration diagnostics report detected adapters and explicitly identify the
software-rendered state. Tests use synthetic PCI records to validate
classification and capacity handling; they do not simulate a hardware driver.
